//! Apps you picked whose windows haven't come yet: which window is whose, and the place each keeps.

use std::time::{Duration, Instant};

use spatil_world::placing::together;
use spatil_world::village::{Destination, PLACES, Stand, Villages};

/// An app that has shown nothing for this long didn't open.
pub const GIVES_UP: Duration = Duration::from_secs(15);
/// How long it says so.
pub const SAYS_SO: Duration = Duration::from_secs(3);
/// How long it says why, where there is something you can do about it. Longer, as it is more to read.
pub const SAYS_WHY: Duration = Duration::from_secs(8);
/// How long a pick whose window came is remembered: as long as its token is good.
const REMEMBERED: Duration = Duration::from_secs(30);
/// How often an app that got no X11 is looked at, to see whether it has given up.
const LOOKS_AGAIN: Duration = Duration::from_millis(250);

#[derive(Debug, Clone)]
pub struct Pick<W> {
    pub number: u32,
    /// What keeps its place among the villages. No window.
    pub stand_in: W,
    pub to: Destination<W>,
    /// Its window, once it has one that doesn't show yet.
    pub window: Option<W>,
    /// Its window comes up to you: you haven't gone to something else.
    pub comes_up: bool,
    pub since: Instant,
    pub failed: Option<Instant>,
    /// It wanted X11 and was turned away, by the process that asked.
    pub turned_away: Option<(u32, NoX11)>,
    pid: Option<u32>,
}

/// Why no X11 app can open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoX11 {
    Off,
    /// The program that shows them isn't there.
    Missing,
    /// It is there, and can't be used this way.
    TooOld,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// It says that it didn't open.
    Failed(u32),
    /// It has said so for long enough.
    Gone(u32),
}

pub struct Picks<W> {
    list: Vec<Pick<W>>,
    last: u32,
    came: Vec<(u32, Instant)>,
}

impl<W> Default for Picks<W> {
    fn default() -> Self {
        Self { list: Vec::new(), last: 0, came: Vec::new() }
    }
}

impl<W: Copy + PartialEq> Picks<W> {
    pub fn list(&self) -> &[Pick<W>] {
        &self.list
    }

    pub fn get(&self, number: u32) -> Option<&Pick<W>> {
        self.list.iter().find(|pick| pick.number == number)
    }

    pub fn next_number(&mut self) -> u32 {
        self.last = self.last.wrapping_add(1);
        self.last
    }

    /// The newest is the one that comes up to you. Without a `pid` it couldn't be started.
    pub fn add(&mut self, number: u32, stand_in: W, to: Destination<W>, pid: Option<u32>, now: Instant) {
        self.leave();
        let failed = pid.is_none().then_some(now);
        self.list.push(Pick { number, stand_in, to, window: None, comes_up: true, since: now, failed, turned_away: None, pid });
    }

    /// You went to something else: what comes now waits in its place.
    pub fn leave(&mut self) {
        self.list.iter_mut().for_each(|pick| pick.comes_up = false);
    }

    /// You picked something and then went to something else.
    pub fn left_any(&self) -> bool {
        self.list.iter().any(|pick| !pick.comes_up)
    }

    /// The pick a new window answers: the one its token names, else the one its process, or a
    /// parent of it, was started for.
    pub fn answered_by(&self, token: Option<u32>, family: &[u32]) -> Option<&Pick<W>> {
        let open = || self.list.iter().filter(|pick| pick.window.is_none());
        let named = token.and_then(|number| open().find(|pick| pick.number == number));
        // The nearest process counts: one app may have started another.
        named.or_else(|| family.iter().find_map(|pid| open().find(|pick| pick.pid == Some(*pid))))
    }

    /// It asked for X11 as process `by`. It may still have another way, so this alone is no failure.
    pub fn turn_away(&mut self, number: u32, by: u32, why: NoX11) {
        if let Some(pick) = self.list.iter_mut().find(|pick| pick.number == number) {
            pick.turned_away = Some((by, why));
        }
    }

    /// Those that were turned away and have ended since failed: there is nothing left to wait for.
    pub fn end_turned_away(&mut self, now: Instant, ended: impl Fn(u32) -> bool) {
        for pick in self.list.iter_mut().filter(|pick| pick.window.is_none() && pick.failed.is_none()) {
            let all_ended = pick.turned_away.is_some_and(|(by, _)| ended(by)) && pick.pid.is_none_or(&ended);
            pick.failed = all_ended.then_some(now);
        }
    }

    pub fn of_window(&self, window: W) -> Option<&Pick<W>> {
        self.list.iter().find(|pick| pick.window == Some(window))
    }

    pub fn has_window(&mut self, number: u32, window: W) {
        if let Some(pick) = self.list.iter_mut().find(|pick| pick.number == number) {
            pick.window = Some(window);
        }
    }

    /// Its window closed before it showed.
    pub fn forget_window(&mut self, window: W) {
        self.list.iter_mut().filter(|pick| pick.window == Some(window)).for_each(|pick| pick.window = None);
    }

    /// Its window shows, or came forward.
    pub fn end(&mut self, number: u32, now: Instant) -> Option<Pick<W>> {
        let at = self.list.iter().position(|pick| pick.number == number)?;
        self.came.push((number, now));
        Some(self.list.remove(at))
    }

    pub fn has_come(&self, number: u32) -> bool {
        self.came.iter().any(|(came, _)| *came == number)
    }

    /// Ended without a window.
    pub fn dismiss(&mut self, number: u32) -> Option<Pick<W>> {
        let at = self.list.iter().position(|pick| pick.number == number)?;
        Some(self.list.remove(at))
    }

    /// When the next one changes by itself. One that was turned away has to be looked after, since
    /// nothing says that its process ended.
    pub fn next_change(&self, now: Instant) -> Option<Instant> {
        let open = self.list.iter().filter(|pick| pick.window.is_none());
        open.map(|pick| match (pick.failed, pick.turned_away) {
            (Some(at), Some(_)) => at + SAYS_WHY,
            (Some(at), None) => at + SAYS_SO,
            (None, Some(_)) => now + LOOKS_AGAIN,
            (None, None) => pick.since + GIVES_UP,
        })
        .min()
    }

    pub fn tick(&mut self, now: Instant) -> Vec<Change> {
        self.came.retain(|(_, at)| now - *at < REMEMBERED);
        let mut changes = Vec::new();
        for pick in self.list.iter_mut().filter(|pick| pick.window.is_none()) {
            match pick.failed {
                Some(at) if now - at >= if pick.turned_away.is_some() { SAYS_WHY } else { SAYS_SO } => changes.push(Change::Gone(pick.number)),
                None if now - pick.since >= GIVES_UP => {
                    pick.failed = Some(now);
                    changes.push(Change::Failed(pick.number));
                }
                _ => {}
            }
        }
        changes
    }

    /// The villages as they will be once every window has come. A place that is gone or taken is
    /// chosen `again`.
    pub fn kept(&mut self, villages: &Villages<W>, again: impl Fn(&Villages<W>, u32) -> Destination<W>) -> Villages<W> {
        let mut kept = villages.clone();
        for pick in self.list.iter_mut().filter(|pick| pick.window.is_none()) {
            let free = !matches!(pick.to, Destination::Place(to) if kept.at(to).is_some());
            if !free || !kept.settle(pick.stand_in, pick.to) {
                pick.to = again(&kept, pick.number);
                kept.settle(pick.stand_in, pick.to);
            }
        }
        kept
    }

    /// `window` has just taken the place of `stand_in`, on its own if `kept` had it in a village
    /// only picks were in: the others stay beside it.
    pub fn stay_beside(&mut self, kept: &Villages<W>, villages: &Villages<W>, stand_in: W, window: W) {
        let (Some(at), Some(stand)) = (kept.address_of(stand_in), villages.stand_of(window)) else { return };
        for pick in self.list.iter_mut().filter(|pick| pick.window.is_none() && pick.stand_in != stand_in) {
            let own = kept.address_of(pick.stand_in).filter(|own| own.village == at.village);
            if let Some((own, square)) = own.and_then(|own| Some((own, kept.square_of(own)?))) {
                pick.to = together(window, &stand, square.spot(own), own.floor);
            }
        }
    }
}

/// How to put a window among `villages` where `who` is in `kept`.
pub fn taking<W: Copy + PartialEq>(kept: &Villages<W>, villages: &Villages<W>, who: W) -> Option<Destination<W>> {
    if let Some(stand) = kept.stand_of(who) {
        return Some(Destination::Alone(stand));
    }
    let at = kept.address_of(who)?;
    if villages.village(at.village).is_some() {
        return Some(Destination::Place(at));
    }
    // A village that starts with this window, beside one on its own if there is one.
    let square = kept.square_of(at)?;
    let alone = kept.in_village(at.village).into_iter().find_map(|window| Some((window, villages.stand_of(window)?)));
    // The one that was alone takes the middle of its floor.
    let beside = |stand: &Stand| at.building == 1 && (at.floor, at.place) != (stand.floor, PLACES / 2);
    Some(match alone.filter(|(_, stand)| beside(stand)) {
        Some((with, _)) => Destination::Together { with, square, floor: at.floor, place: at.place },
        None => Destination::Alone(Stand { at: square.spot(at), heading: square.heading_to(at), floor: at.floor }),
    })
}

#[cfg(test)]
#[path = "../tests/state/picks.rs"]
mod tests;
