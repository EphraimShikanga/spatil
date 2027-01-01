//! Everything that happens to a frame before it is drawn, and when each has to happen again.

use std::time::{Duration, Instant};

use crate::redraw::Next;
use crate::scene::animation::{self, Tween};
use crate::scene::components::{Give, Spring, Velocity};
use crate::state::SpatilState;

/// The longest step of a movement; a longer pause is not a leap.
const LONGEST_STEP_MS: f32 = 50.0;

type Job = fn(&mut SpatilState, f32) -> Next;

/// In the order they run. One that isn't here doesn't run, and one that doesn't say when it has to
/// run again doesn't compile. The names are what `frame_stats` gives as the reason of a frame.
const JOBS: [(&str, Job); 47] = [
    ("popups", |s, _| s.still(|s| s.popups.cleanup())),
    ("a window in the middle", |s, _| s.still(Self_::raise_pending_spotlights)),
    ("panels of other programs", |s, _| s.still(Self_::update_hud_layout)),
    ("a window's movement", |s, dt| s.still(|s| s.move_windows(dt))),
    ("a window opens", Self_::tick_opening),
    ("a dialog", Self_::tick_dialogs),
    ("switching", Self_::tick_switching),
    ("choosing what to capture", |s, _| s.tick_choosing()),
    ("a recording", |s, _| s.tick_recording()),
    ("who is watching", |s, _| s.tick_watchers()),
    ("an app that was asked for", |s, _| s.tick_waiting()),
    ("a window gives way", |s, dt| s.still(|s| s.tick_giving(dt))),
    ("a workspace's name", Self_::tick_names_held),
    ("the layout", |s, _| s.still(Self_::follow_layout)),
    ("what you carry", Self_::tick_carrying),
    ("you move", Self_::walk),
    ("another screen's view", |s, dt| s.tick_output_views(dt)),
    ("windows on the glass", |s, _| s.still(Self_::carry_raised)),
    ("a window that leaves", |s, _| s.still(Self_::carry_leaving)),
    ("a waiting panel", Self_::carry_panels),
    ("the change of worlds", Self_::change_worlds),
    ("the screens' lenses", Self_::tick_lens_ease),
    ("the dark behind a window", Self_::tick_backdrop),
    ("the glass", |s, _| s.tick_glass()),
    ("the lock", |s, _| s.still(Self_::tick_session_lock)),
    ("night light", Self_::tick_night_light),
    ("what keeps the screen on", |s, _| s.still(Self_::tick_idle_holds)),
    ("the idle dim", Self_::tick_idle_dim),
    ("the orb", Self_::tick_shell),
    ("a size for a window", |s, _| s.still(Self_::flush_resize)),
    ("the line between tiles", |s, _| s.still(Self_::flush_line)),
    // Focus changes and moving windows both start or end constraints; never from inside
    // focus_changed, which may run under the pointer's lock.
    ("a held pointer", |s, _| s.still(Self_::refresh_pointer_constraint)),
    ("shortcuts an app keeps", |s, _| s.still(Self_::refresh_shortcuts_inhibitors)),
    ("the input method", |s, _| s.still(Self_::sync_input_method)),
    ("modifiers", |s, _| s.still(Self_::tell_modifiers)),
    ("the pointer", |s, _| s.still(Self_::dress_pointer)),
    ("the orb's words", |s, _| s.still(|s| s.shell.publish_hud_text(&mut s.wgpu_state.hud))),
    ("what to capture", |s, _| s.still(Self_::draw_choosing)),
    ("the world", |s, _| s.still(|s| s.wgpu_state.pose_world(&mut s.world))),
    ("the cameras", |s, _| s.still(Self_::derive_output_cameras)),
    ("the magnifier", Self_::tick_magnifier),
    ("an icon on its way", Self_::tick_picked_icon),
    ("an app that doesn't answer", Self_::tick_frozen),
    ("the back of a window", |s, _| s.still(Self_::tick_window_backs)),
    ("names and constellations", Self_::tick_scenery),
    ("a window moves", |s, _| Next::moving(s.windows_move())),
    ("you travel", |s, _| Next::moving(s.wgpu_state.body.moving())),
];

type Self_ = SpatilState;

/// How far a value has to go still, in one step; it stops there.
pub(crate) fn step_to(value: &mut f32, target: f32, step: f32) -> bool {
    *value += (target - *value).clamp(-step, step);
    *value != target
}

impl SpatilState {
    /// What only follows from the rest: it never moves by itself.
    fn still(&mut self, job: impl FnOnce(&mut Self)) -> Next {
        job(self);
        Next::Rest
    }

    /// Every job once. When the first of them has to run again, and which one that is.
    pub(crate) fn run_jobs(&mut self, dt_ms: f32) -> (Next, &'static str) {
        let dt_ms = dt_ms.min(LONGEST_STEP_MS);
        let mut soonest = (self.reveal_pending(), "a window waits to be placed");
        for (name, job) in JOBS {
            let next = job(self, dt_ms);
            if soonest.0.or(next) != soonest.0 {
                soonest = (next, name);
            }
        }
        soonest
    }

    /// The jobs for a design fixture, which moves the time by hand and draws every step.
    pub fn tick_animations(&mut self, dt_ms: f32) {
        for (_, job) in JOBS {
            let _ = job(self, dt_ms.min(LONGEST_STEP_MS));
        }
    }

    fn move_windows(&mut self, dt_ms: f32) {
        for id in animation::update(&mut self.world, dt_ms) {
            self.wgpu_state.remove_texture(&id);
        }
        let physics = self.physics();
        animation::integrate(&mut self.world, dt_ms, physics);
    }

    /// Asked last, since any job may have started one.
    pub(crate) fn windows_move(&self) -> bool {
        self.world.query::<&Tween>().iter().next().is_some()
            || self.world.query::<(&Velocity, &Spring)>().iter().next().is_some()
            || self.world.query::<&Give>().iter().next().is_some()
    }

    fn walk(&mut self, dt_ms: f32) -> Next {
        let family = self.standing_family();
        let pace = self.travel_pace();
        let was_moving = self.wgpu_state.body.moving();
        self.wgpu_state.body.tick(dt_ms / 1000.0, pace, family);
        self.hold_window();
        let moves = self.wgpu_state.body.moving();
        let arrived = was_moving && !moves;
        if arrived && self.drag.is_none() && !self.travel.going() && !self.cursor.touched && !self.screen_off() {
            self.point_again();
        }
        // On arrival something else may be under the pointer.
        Next::moving(moves || arrived || pace.forward != 0.0 || pace.right != 0.0)
    }

    fn change_worlds(&mut self, dt_ms: f32) -> Next {
        self.wgpu_state.scene_transition.tick(dt_ms);
        Next::moving(self.wgpu_state.scene_transition.active)
    }

    /// Real time since the last frame. Movements step by less after a rest; what waits doesn't.
    pub(crate) fn passed_ms(&self, dt_ms: f32) -> f32 {
        self.shell.passed_ms.max(dt_ms)
    }
}

/// `ms` from now.
pub(crate) fn in_ms(ms: f32) -> Next {
    Next::At(Instant::now() + Duration::from_secs_f32(ms.max(0.0) / 1000.0))
}
