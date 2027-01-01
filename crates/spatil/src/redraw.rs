//! A screen is drawn when something on it changed, moves or is due, and rests otherwise.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Rectangle};

use crate::backend::OutputTarget;
use crate::renderer::cursor::CursorDraw;
use crate::state::SpatilState;

pub type Next = spatil_world::next::Next<Instant>;

/// A host desktop that hides our window doesn't say so: after this long without an answer, what
/// needs no picture goes on.
const UNANSWERED: Duration = Duration::from_millis(250);
/// A screen that says no rate.
const USUAL_HZ: u32 = 60;

/// What one screen is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Paint {
    #[default]
    Resting,
    /// Drawn at the end of this turn of the loop.
    Wanted,
    /// On its way to the screen. Another before it is there would fail, so it is only noted.
    Flying { again: bool },
}

impl Paint {
    pub fn want(&mut self) {
        *self = match self {
            Self::Flying { .. } => Self::Flying { again: true },
            Self::Resting | Self::Wanted => Self::Wanted,
        };
    }

    pub fn land(&mut self) {
        if let Self::Flying { again } = self {
            *self = if *again { Self::Wanted } else { Self::Resting };
        }
    }

    /// Something is drawn without being asked again.
    pub fn due(self) -> bool {
        matches!(self, Self::Wanted | Self::Flying { again: true })
    }
}

/// A frame that is only drawn so that somebody gets a picture of it: the screen looks as before.
pub const PICTURE: &str = "a picture is wanted";
pub const PICTURE_AGAIN: &str = "what is still is captured again";

fn for_a_picture(why: &str) -> bool {
    matches!(why, PICTURE | PICTURE_AGAIN)
}

#[derive(Debug, Default)]
pub struct Painting {
    pub paint: Paint,
    /// Why the next frame is wanted.
    why: &'static str,
    /// Why the last one was drawn.
    drawn_for: &'static str,
    began: Option<Instant>,
    /// Counts the frames, so a late timer knows its own.
    flight: u64,
    /// The host desktop didn't show the last one.
    pub(crate) unanswered: bool,
    /// The view the last frame was drawn from.
    pub(crate) seen_from: Option<cgmath::Matrix4<f32>>,
    /// When the frames of the last second began.
    lately: VecDeque<Instant>,
}

impl Painting {
    pub fn want(&mut self, why: &'static str) {
        // Any other reason counts for more: what is captured looks different then.
        if !self.paint.due() || for_a_picture(self.why) {
            self.why = why;
        }
        self.paint.want();
    }

    /// Which frame is the newest.
    pub(crate) fn flight(&self) -> u64 {
        self.flight
    }

    /// The frame being drawn may look different from the last one.
    pub(crate) fn news(&self) -> bool {
        !for_a_picture(self.drawn_for)
    }

    fn begin(&mut self, now: Instant) {
        self.paint = Paint::Flying { again: false };
        self.drawn_for = self.why;
        self.flight += 1;
        self.began = Some(now);
        self.forget_old(now);
        self.lately.push_back(now);
    }

    fn forget_old(&mut self, now: Instant) {
        while self.lately.front().is_some_and(|at| now - *at > Duration::from_secs(1)) {
            self.lately.pop_front();
        }
    }

    pub fn report(&self) -> serde_json::Value {
        let now = Instant::now();
        serde_json::json!({
            "frames_last_second": self.lately.iter().filter(|at| now - **at <= Duration::from_secs(1)).count(),
            "resting": self.paint == Paint::Resting,
            "last_frame_for": self.drawn_for,
            "last_frame_ms_ago": self.began.map(|at| (now - at).as_millis() as u64),
        })
    }
}

/// What a backend made of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Painted {
    /// The backend says when it is there.
    Flying,
    /// Nothing says so: it counts as there at this moment.
    Until(Instant),
    /// Nothing was shown; again one refresh later.
    Not,
    /// For tests: a screen that never says so.
    Lost,
}

#[derive(Debug, Default)]
pub struct Redraw {
    /// When something happens by itself, as the last run of the jobs said.
    moment: Option<(Instant, &'static str)>,
    /// Asked for besides that.
    asked: Option<(Instant, &'static str)>,
    armed: Option<(Instant, RegistrationToken)>,
    /// Something was done to the world: what follows from it shows one frame later.
    settle: bool,
    /// The last run of the jobs left something moving.
    moving: bool,
    /// No screen could be drawn.
    dark: bool,
    /// When the jobs last ran, on the monotonic clock.
    clock: Option<Duration>,
    /// The pointer moved or looks different.
    pub(crate) pointer: bool,
    /// An app gave its pointer another picture.
    pub(crate) pointer_drawn: bool,
    /// When an animated pointer shows its next picture.
    pointer_moves: Option<(Instant, RegistrationToken)>,
    /// When apps were last answered without a frame.
    answered: Option<Instant>,
    /// When apps are answered that no frame answers.
    answers: Option<(Instant, RegistrationToken)>,
}

pub fn monotonic() -> Duration {
    smithay::utils::Clock::<smithay::utils::Monotonic>::new().now().into()
}

fn sooner(a: Option<(Instant, &'static str)>, b: Option<(Instant, &'static str)>) -> Option<(Instant, &'static str)> {
    a.into_iter().chain(b).min_by_key(|(at, _)| *at)
}

impl SpatilState {
    /// Something changed that may show anywhere.
    pub fn wake(&mut self, why: &'static str) {
        self.redraw.settle = true;
        self.want_all(why);
    }

    /// Output `index` alone looks different.
    pub fn wake_output(&mut self, index: usize, why: &'static str) {
        if let Some(slot) = self.outputs.get_mut(index) {
            slot.painting.want(why);
        }
    }

    /// Every screen is drawn at `at`, if not before.
    pub fn wake_at(&mut self, at: Instant, why: &'static str) {
        self.redraw.asked = sooner(self.redraw.asked, Some((at, why)));
    }

    fn want_all(&mut self, why: &'static str) {
        for slot in self.outputs.iter_mut() {
            slot.painting.want(why);
        }
    }

    pub(crate) fn period_of(&self, index: usize) -> Duration {
        let mhz = self.outputs.get(index).map_or(0, |slot| slot.info.current.refresh).max(0) as u64;
        Duration::from_nanos(1_000_000_000_000 / if mhz > 0 { mhz } else { u64::from(USUAL_HZ) * 1000 })
    }

    /// Whether output `index` shows what is drawn on it.
    pub(crate) fn can_draw(&self, index: usize) -> bool {
        match self.outputs.get(index).map(|slot| &slot.target) {
            Some(OutputTarget::Drm(target)) => self.backend.active() && target.draws(),
            Some(OutputTarget::Nested(_) | OutputTarget::Headless(_)) => !self.output_dark(index),
            Some(OutputTarget::OnRequest) | None => false,
        }
    }

    /// Some screen shows what is drawn, whether or not anything has to be.
    pub(crate) fn screens_draw(&self) -> bool {
        (0..self.outputs.len()).any(|i| self.can_draw(i) && self.outputs.get(i).is_some_and(|slot| !slot.painting.unanswered))
    }

    /// The one place where screens are drawn, after every turn of the loop. True: one was.
    pub fn paint_screens(&mut self) -> bool {
        if self.redraw.pointer {
            self.redress_pointer();
        }
        let mut painted = false;
        let mut dark = true;
        // By place: drawing never adds or removes an output, but what it runs may.
        for index in 0..self.outputs.len() {
            if !self.can_draw(index) {
                continue;
            }
            dark = false;
            if self.outputs.get(index).is_some_and(|slot| slot.painting.paint == Paint::Wanted) {
                self.paint(index);
                painted = true;
            }
        }
        self.redraw.dark |= dark;
        self.rest();
        painted
    }

    fn paint(&mut self, index: usize) {
        let now = Instant::now();
        let period = self.period_of(index);
        let Some(slot) = self.outputs.get_mut(index) else { return };
        slot.painting.begin(now);
        if !matches!(slot.target, OutputTarget::Drm(_)) {
            slot.vblank.landed_at(monotonic(), &mut slot.frame_stats);
        }
        let (name, flight) = (slot.info.name.clone(), slot.painting.flight);
        let painted = match &slot.target {
            OutputTarget::Drm(_) => self.paint_drm(index),
            OutputTarget::Headless(_) => self.paint_headless(index),
            OutputTarget::Nested(_) => self.paint_window(index),
            OutputTarget::OnRequest => return,
        };
        match painted {
            Painted::Flying if self.backend.native() => {}
            Painted::Lost => {}
            Painted::Flying => self.land_at(name, flight, now + UNANSWERED, true),
            Painted::Until(at) => self.land_at(name, flight, at, false),
            Painted::Not => {
                self.wake_output(index, "again after a frame that was not shown");
                self.land_at(name, flight, now + period, false);
            }
        }
    }

    fn land_at(&mut self, name: String, flight: u64, at: Instant, unanswered: bool) {
        let landed = self.loop_handle.insert_source(Timer::from_deadline(at), move |_, _, state: &mut SpatilState| {
            if let Some(index) = state.outputs.index_of(&name)
                && let Some(slot) = state.outputs.get_mut(index)
                && slot.painting.flight == flight
                && matches!(slot.painting.paint, Paint::Flying { .. })
            {
                slot.painting.unanswered |= unanswered;
                slot.painting.paint.land();
                state.straight_landed(index);
            }
            TimeoutAction::Drop
        });
        if let Err(err) = landed {
            tracing::error!("no timer for the end of a frame: {err}");
        }
    }

    /// One step of everything, for the frame that output `index` is about to get.
    pub(crate) fn step(&mut self, index: usize) {
        let now = self.outputs.get_mut(index).and_then(|slot| slot.vblank.landed.take()).unwrap_or_else(monotonic);
        let since = self.redraw.clock.map_or(Duration::ZERO, |last| now.saturating_sub(last)).as_secs_f32() * 1000.0;
        self.redraw.clock = Some(now);
        let dark = std::mem::take(&mut self.redraw.dark);
        // After a rest nothing has been on its way for that long.
        let dt = if self.redraw.moving && !dark { since } else { since.min(self.period_of(index).as_secs_f32() * 1000.0) };
        // What says something stays for its time on a screen that shows it.
        self.shell.passed_ms = if dark { dt } else { since };
        let settles = std::mem::take(&mut self.redraw.settle);
        self.redraw.asked = self.redraw.asked.filter(|(at, _)| *at > Instant::now());

        let (next, why) = self.run_jobs(dt);
        self.redraw.moment = match next {
            Next::At(at) => Some((at, why)),
            Next::Now | Next::Rest => None,
        };
        let always = self.config.debug.always_draw;
        let moves = next == Next::Now || settles || always;
        let why = match next {
            Next::Now => why,
            _ if always => "always_draw",
            _ => "what follows from a change",
        };
        if moves {
            self.want_all(why);
        } else if self.redraw.moving {
            // The last step was made on this screen alone.
            for (_, slot) in self.outputs.iter_mut().enumerate().filter(|(i, _)| *i != index) {
                slot.painting.want("the end of a movement");
            }
        }
        self.redraw.moving = moves;
        self.greet_returning(index);
    }

    /// Screens with nothing to do stop their clocks, and what is due by itself gets its timer.
    fn rest(&mut self) {
        let still = !(0..self.outputs.len()).any(|i| self.can_draw(i) && self.outputs.get(i).is_some_and(|slot| slot.painting.paint.due()));
        for slot in self.outputs.iter_mut() {
            if slot.painting.paint == Paint::Resting && slot.vblank.last.take().is_some() {
                slot.vblank.landed = None;
                slot.frame_stats.record_rest();
            }
        }
        if !still {
            return;
        }
        let due = sooner(self.redraw.moment, self.redraw.asked);
        if self.redraw.armed.as_ref().map(|(at, _)| *at) == due.map(|(at, _)| at) {
            return;
        }
        if let Some((_, token)) = self.redraw.armed.take() {
            self.loop_handle.remove(token);
        }
        let Some((at, why)) = due else { return };
        let armed = self.loop_handle.insert_source(Timer::from_deadline(at), move |_, _, state: &mut SpatilState| {
            state.redraw.armed = None;
            state.redraw.moment = None;
            state.want_all(why);
            TimeoutAction::Drop
        });
        match armed {
            Ok(token) => self.redraw.armed = Some((at, token)),
            Err(err) => tracing::error!("no timer for {why}: {err}"),
        }
    }

    /// Dresses the pointer between two frames. A pointer on its own plane needs no more; one that is
    /// part of the picture has the screens drawn that show it.
    fn redress_pointer(&mut self) {
        let drawn = std::mem::take(&mut self.redraw.pointer_drawn);
        let before = self.wgpu_state.cursor_draw.clone();
        let plane = self.wgpu_state.cursor_plane_draw.is_some();
        self.dress_pointer();
        let after = self.wgpu_state.cursor_draw.clone();
        let captured = self.capture.orders.busy();
        if before == after && !drawn && !(captured && plane) {
            return;
        }
        for index in 0..self.outputs.len() {
            let on = |draw: &Option<CursorDraw>| draw.as_ref().is_some_and(|draw| self.outputs.get(index).is_some_and(|slot| touches(&slot.rect(), &draw.corners)));
            if captured || on(&before) || on(&after) {
                self.wake_output(index, "the pointer");
            }
        }
    }

    /// Decides how the pointer looks, and when an animated one looks different.
    pub(crate) fn dress_pointer(&mut self) {
        self.redraw.pointer = false;
        self.update_cursor();
        let next = self.pointer_changes();
        if let Some((at, token)) = self.redraw.pointer_moves.take() {
            if next == Some(at) {
                self.redraw.pointer_moves = Some((at, token));
                return;
            }
            self.loop_handle.remove(token);
        }
        let Some(at) = next else { return };
        let set = self.loop_handle.insert_source(Timer::from_deadline(at), |_, _, state: &mut SpatilState| {
            state.redraw.pointer_moves = None;
            state.redraw.pointer = true;
            TimeoutAction::Drop
        });
        match set {
            Ok(token) => self.redraw.pointer_moves = Some((at, token)),
            Err(err) => tracing::error!("no timer for the pointer: {err}"),
        }
    }

    /// An app waits for an answer that no frame may bring: it gets one at `at`.
    pub(crate) fn answer_apps_at(&mut self, at: Instant) {
        if self.redraw.answers.as_ref().is_some_and(|(set, _)| *set <= at) {
            return;
        }
        if let Some((_, token)) = self.redraw.answers.take() {
            self.loop_handle.remove(token);
        }
        let set = self.loop_handle.insert_source(Timer::from_deadline(at), |_, _, state: &mut SpatilState| {
            state.redraw.answers = None;
            state.redraw.answered = Some(Instant::now());
            state.answer_apps();
            TimeoutAction::Drop
        });
        match set {
            Ok(token) => self.redraw.answers = Some((at, token)),
            Err(err) => tracing::error!("no timer for the answers to apps: {err}"),
        }
    }

    /// One refresh after output `index` was last drawn or apps were last answered, or now if that
    /// is past: an app that asks again at once is never answered faster than a screen would.
    pub(crate) fn next_refresh(&self, index: usize) -> Instant {
        let began = self.outputs.get(index).and_then(|slot| slot.painting.began);
        let now = Instant::now();
        began.max(self.redraw.answered).map_or(now, |at| (at + self.period_of(index)).max(now))
    }

    /// For `frame_stats`: what every screen is doing.
    pub(crate) fn painting_report(&self) -> serde_json::Value {
        let screens: serde_json::Map<String, serde_json::Value> =
            self.outputs.iter().enumerate().map(|(index, slot)| {
                let mut report = slot.painting.report();
                self.report_straight(index, &mut report);
                (slot.name().to_string(), report)
            }).collect();
        screens.into()
    }
}

/// Some of what has these corners is on `screen`.
fn touches(screen: &Rectangle<i32, Logical>, corners: &[[f32; 2]; 4]) -> bool {
    let span = |axis: usize| {
        let along = corners.map(|corner| corner[axis]);
        (along.into_iter().fold(f32::INFINITY, f32::min), along.into_iter().fold(f32::NEG_INFINITY, f32::max))
    };
    let ((left, right), (top, bottom)) = (span(0), span(1));
    let (from, to) = (screen.loc.to_f64(), (screen.loc + screen.size).to_f64());
    f64::from(right) > from.x && f64::from(left) < to.x && f64::from(bottom) > from.y && f64::from(top) < to.y
}

#[cfg(test)]
#[path = "tests/redraw.rs"]
mod tests;
