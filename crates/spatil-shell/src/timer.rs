//! A timer started from the drawer, the line that shows what is left of it, and its end.

use spatil_hud::gap_line::{GapLine, Round};
use spatil_hud::widgets::{hex, mix};

use crate::{Next, Shell};

const SECOND: u64 = 1000;
const MINUTE: u64 = 60 * SECOND;
const HOUR: u64 = 60 * MINUTE;
pub(crate) const LONGEST: u64 = 24 * HOUR;
/// How many letters of "timer" are enough to offer one.
const LETTERS: usize = 3;
/// With less motion the line gets shorter in this many steps.
const STEPS: f32 = 12.0;

/// What was typed about a timer.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// "timer", or the start of it.
    Timer { whole: bool },
    For { ms: u64, name: String },
    TooLong,
}

/// What one of its rows in the drawer does.
#[derive(Debug, Clone, PartialEq)]
pub enum TimerRow {
    Start { ms: u64, name: String },
    Stop,
    /// Says how to ask for one, and types the word.
    How { too_long: bool },
}

#[derive(Debug, Clone, PartialEq)]
struct Running {
    ends: u64,
    lasts: u64,
    name: String,
}

#[derive(Default)]
pub struct TimerRuntime {
    /// The host's clock in milliseconds, which also counts while the computer sleeps.
    pub now: u64,
    /// The line is on.
    line: bool,
    running: Option<Running>,
    /// What the one that ended was, until someone closes it.
    over: Option<String>,
    /// That has been on the screen.
    seen: bool,
    /// It was closed over a fullscreen window, and is on its way out.
    pub(crate) leaves: bool,
}

/// A number and its unit in one word, such as "90s" or "1.5h", or only one of the two.
fn part(word: &str) -> Option<(Option<f64>, Option<u64>)> {
    let digits = word.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(word.len());
    let number = match &word[..digits] {
        "" => None,
        digits => Some(digits.parse::<f64>().ok()?),
    };
    let unit = match &word[digits..] {
        "" => None,
        "s" | "sec" | "secs" | "second" | "seconds" => Some(SECOND),
        "m" | "min" | "mins" | "minute" | "minutes" => Some(MINUTE),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(HOUR),
        _ => return None,
    };
    (number.is_some() || unit.is_some()).then_some((number, unit))
}

/// "1h30m" as "1h" and "30m".
fn split(word: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut letters = false;
    for (at, c) in word.char_indices() {
        if letters && c.is_ascii_digit() {
            out.push(&word[from..at]);
            from = at;
        }
        letters = !c.is_ascii_digit() && c != '.';
    }
    out.push(&word[from..]);
    out
}

/// What `text` asks of the timer: "timer 10", "timer 90s", "timer 1h 30m tea". A number alone is minutes.
pub fn read(text: &str) -> Option<Asked> {
    let mut words = text.split_whitespace();
    let first = words.next()?.to_lowercase();
    let rest: Vec<&str> = words.collect();
    if rest.is_empty() {
        let starts = first.chars().count() >= LETTERS && "timer".starts_with(&first);
        return starts.then_some(Asked::Timer { whole: first == "timer" });
    }
    if first != "timer" {
        return None;
    }
    let (mut ms, mut waits, mut last, mut used) = (0.0, None, None, 0);
    'words: for word in &rest {
        let lower = word.to_lowercase();
        let Some(parts) = split(&lower).into_iter().map(part).collect::<Option<Vec<_>>>() else { break };
        for (number, unit) in parts {
            match (number, unit, waits) {
                (Some(number), Some(unit), None) => ms += number * unit as f64,
                // The unit may be the next word.
                (Some(number), None, None) => waits = Some(number),
                (None, Some(unit), Some(number)) => (ms, waits) = (ms + number * unit as f64, None),
                _ => break 'words,
            }
            last = unit.or(last);
        }
        used += 1;
    }
    if let Some(number) = waits {
        ms += number * if last == Some(MINUTE) { SECOND } else { MINUTE } as f64;
    }
    if used == 0 || ms < SECOND as f64 {
        return Some(Asked::Timer { whole: true });
    }
    if ms > LONGEST as f64 {
        return Some(Asked::TooLong);
    }
    Some(Asked::For { ms: ms.round() as u64, name: rest[used..].join(" ") })
}

fn parts(ms: u64) -> [(u64, &'static str); 3] {
    let seconds = ms.div_ceil(SECOND);
    [(seconds / 3600, "hour"), (seconds / 60 % 60, "minute"), (seconds % 60, "second")]
}

/// "10 minute", as in "a 10 minute timer".
fn lasting(ms: u64) -> String {
    let parts = parts(ms).into_iter().filter(|(n, _)| *n > 0).map(|(n, unit)| format!("{n} {unit}"));
    parts.collect::<Vec<_>>().join(" ")
}

fn article(number: &str) -> &'static str {
    let first = number.split(' ').next().unwrap_or_default();
    if first.starts_with('8') || first == "11" || first == "18" { "an" } else { "a" }
}

/// What is left, in the units that matter: "1 hour 5 minutes", "6 minutes", "40 seconds".
fn left(ms: u64) -> String {
    // Minutes are rounded up, so "1 minute" is never less than one.
    let ms = if ms > MINUTE { ms.div_ceil(MINUTE) * MINUTE } else { ms };
    let parts = parts(ms).into_iter().filter(|(n, _)| *n > 0).map(|(n, unit)| format!("{n} {unit}{}", if n == 1 { "" } else { "s" }));
    parts.collect::<Vec<_>>().join(" ")
}

impl TimerRuntime {
    fn left(&self) -> Option<(u64, f32)> {
        let running = self.running.as_ref()?;
        let left = running.ends.saturating_sub(self.now);
        Some((left, left as f32 / running.lasts.max(1) as f32))
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// The row for what was typed, and whether it goes before everything else that was found.
    pub(crate) fn row(&self, text: &str) -> Option<(TimerRow, bool)> {
        Some(match read(text)? {
            Asked::For { ms, name } => (TimerRow::Start { ms, name }, true),
            Asked::TooLong => (TimerRow::How { too_long: true }, true),
            Asked::Timer { whole } if self.is_running() => (TimerRow::Stop, whole),
            Asked::Timer { whole } => (TimerRow::How { too_long: false }, whole),
        })
    }

    /// Its two lines.
    pub(crate) fn says(&self, row: &TimerRow) -> [String; 2] {
        let left = self.left().map(|(ms, _)| left(ms));
        match row {
            TimerRow::Start { ms, name } => {
                let lasting = lasting(*ms);
                let tells = if self.line { "A line round the screen shows what is left" } else { "The orb tells you when it is over" };
                let what = format!("Start {} {lasting} timer", article(&lasting));
                let named = if name.is_empty() { what } else { format!("{what} for \u{201c}{name}\u{201d}") };
                let does = left.map_or(tells.to_string(), |left| format!("Replaces the one with {left} left"));
                [named, does]
            }
            TimerRow::Stop => ["Stop the timer".to_string(), format!("{} left", left.unwrap_or_default())],
            TimerRow::How { too_long: false } => ["Start a timer".to_string(), "Type how long, such as timer 10, timer 90s or timer 1h 30m".to_string()],
            TimerRow::How { too_long: true } => ["That is too long for a timer".to_string(), "The longest is 24 hours".to_string()],
        }
    }

    fn start(&mut self, ms: u64, name: String) {
        *self = Self { now: self.now, line: self.line, ..Self::default() };
        self.running = Some(Running { ends: self.now + ms, lasts: ms, name });
    }

    fn tick(&mut self) {
        if self.running.as_ref().is_some_and(|running| running.ends <= self.now)
            && let Some(running) = self.running.take()
        {
            let what = if running.name.is_empty() { format!("Your {} timer", lasting(running.lasts)) } else { running.name };
            (self.over, self.seen, self.leaves) = (Some(what), false, false);
        }
    }

    /// Without its name, which is someone's own words.
    pub(crate) fn report(&self) -> serde_json::Value {
        serde_json::json!({ "left_ms": self.left().map(|(ms, _)| ms), "over": self.over.is_some(), "seen": self.seen })
    }
}

impl Shell {
    pub(crate) fn tick_timer(&mut self) -> Next {
        self.timer.line = self.theme.timer_line;
        self.timer.tick();
        if self.timer.leaves && (!self.stands_aside || self.gone_into_the_corner()) {
            self.timer.leaves = false;
        }
        let Some((left, _)) = self.timer.left() else { return Next::Rest };
        let said = self.drawer.out() || self.tooltip.visible();
        let says = if said { self.after(SECOND as f64) } else { Next::Rest };
        self.after(left as f64).or(self.line_moves()).or(says)
    }

    /// The line is a pixel shorter, or a step with less motion.
    fn line_moves(&self) -> Next {
        let Some(running) = self.timer.running.as_ref().filter(|_| self.timer_line().is_some()) else { return Next::Rest };
        let steps = if self.theme.fades { STEPS } else { Round::new(self.zone.to_f32(), self.gap).length().max(1.0) };
        self.after(running.lasts as f64 / f64::from(steps))
    }

    /// How long it still runs, in words.
    pub(crate) fn timer_left(&self) -> Option<String> {
        self.timer.left().map(|(ms, _)| left(ms))
    }

    pub(crate) fn pick_timer(&mut self, row: TimerRow) {
        match row {
            TimerRow::Start { ms, name } => self.timer.start(ms, name),
            TimerRow::Stop => self.timer.running = None,
            TimerRow::How { .. } => {}
        }
    }

    /// What is over, once it may be shown.
    pub(crate) fn timer_over(&self) -> Option<&str> {
        let waits = !self.theme.timer_interrupts && (self.stands_aside || self.agent.focus || self.messages_wait);
        self.timer.over.as_deref().filter(|_| !waits)
    }

    /// Its end has the shell on the screen over a fullscreen window.
    pub(crate) fn timer_shows(&self) -> bool {
        self.timer_over().is_some() || self.timer.leaves
    }

    pub(crate) fn timer_seen(&mut self) {
        if self.stands_aside && !self.timer.seen {
            self.come_from_the_corner();
        }
        self.timer.seen = true;
    }

    /// Someone has read that the time is up.
    pub(crate) fn close_timer(&mut self) {
        if self.timer.seen && self.timer.over.take().is_some() {
            self.timer.leaves = self.stands_aside;
        }
    }

    /// The line round the screen, as long as the time that is left.
    pub fn timer_line(&self) -> Option<GapLine> {
        let (_, share) = self.timer.left()?;
        let hidden = self.stands_aside || self.locked || !self.params.enabled || self.drawer.crossed() || self.password.crossed();
        if !self.theme.timer_line || hidden {
            return None;
        }
        let share = if self.theme.fades { (share * STEPS).ceil() / STEPS } else { share };
        let round = Round::new(self.zone.to_f32(), self.gap);
        let width = self.theme.timer_line_width * self.gaps();
        // Lighter than the focus border it runs beside, which is often the same colour.
        let color = mix(self.params.accent_color, hex("#F2F4F8"), 0.4);
        // Whole pixels, so it changes only when there is something to see.
        let len = (round.length() * share).round();
        Some(GapLine::about(round, round.corner(self.orb_corner()), len, width, color))
    }
}

#[cfg(test)]
#[path = "tests/timer.rs"]
mod tests;
