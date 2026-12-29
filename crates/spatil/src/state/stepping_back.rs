//! Stepping back: far enough from a window that its whole floor is in view, and how a new window
//! arrives from there.

use std::time::{Duration, Instant};

use hecs::Entity;
use spatil_config::SessionState;
use spatil_world::landing::{self, Landing, Window};
use spatil_world::village::{Address, PLACES};

use crate::scene::components::WaylandSurface;
use crate::state::SpatilState;

/// How long a new window stands in its place before it comes up to you.
const SHOWS_ITS_PLACE: Duration = Duration::from_millis(400);
/// How often a newcomer is told how to get out of a window that fills the screen.
const HINTS: u8 = 3;

/// A new window in its place, about to come up.
pub struct Arriving {
    pub window: Entity,
    since: Instant,
    output: String,
    /// The glass had windows on it, which went back for this one.
    from_glass: bool,
}

impl Arriving {
    pub(crate) fn came_from_glass(&self) -> bool {
        self.from_glass
    }
}

impl SpatilState {
    /// The windows on `entity`'s floor; one that stands alone has only itself.
    fn floor_of(&self, entity: Entity) -> Vec<Entity> {
        match self.villages.address_of(entity) {
            Some(at) => (0..PLACES).filter_map(|place| self.villages.at(Address { place, ..at })).collect(),
            None => vec![entity],
        }
    }

    /// Every window standing in its place, but for `these`.
    fn standing_but(&self, these: &[Entity]) -> Vec<Window> {
        let everyone = self.villages.everyone().into_iter();
        everyone.filter(|w| !these.contains(w) && !self.is_raised(*w)).filter_map(|w| self.landing_window(w)).collect()
    }

    pub(crate) fn stepped_back_from(&self, entity: Entity, on: usize) -> Option<Landing> {
        let screens = self.screens();
        screens.get(on)?;
        let floor = self.floor_of(entity);
        let windows: Vec<Window> = floor.iter().filter_map(|w| self.landing_window(*w)).collect();
        landing::step_back(&windows, &self.standing_but(&floor), &screens, on, self.wgpu_state.family())
    }

    /// Moves you away from `entity`, still the window you're at, until its whole floor is in view
    /// on output `on`.
    pub(crate) fn step_back_from(&mut self, entity: Entity, on: usize) {
        if let (Some(landing), Some(window)) = (self.stepped_back_from(entity, on), self.landing_window(entity)) {
            self.go_and_land(entity, landing, &window);
        }
    }

    /// Whether all of `entity` shows in its place from where you are or are going, small, with
    /// nothing before it, on a monitor with nothing on its glass.
    pub(crate) fn shows_whole(&self, entity: Entity) -> bool {
        let Some(window) = self.landing_window(entity).filter(|_| !self.is_raised(entity)) else { return false };
        let others = self.standing_but(&[entity]);
        let here = self.glass_here();
        self.screens().iter().zip(self.outputs.iter()).any(|(screen, slot)| {
            (!self.independent() || slot.name() == here)
                && self.glasses.shown(slot.name()).is_empty()
                && window.seen_whole(&self.body_of(slot.name()).place().pose, screen, &others)
        })
    }

    /// The glass has just emptied because you asked: you step back from the window you used.
    pub(crate) fn step_back_after(&mut self, entity: Entity, output: &str) {
        if !self.glasses.shown(output).is_empty() || !self.villages.has(entity) {
            return;
        }
        if let Some(on) = self.outputs.index_of(output) {
            self.step_back_from(entity, on);
        }
    }

    /// A new window shows small in its place, and comes up to you a moment later. It has the
    /// keyboard from the start.
    pub(crate) fn arrive(&mut self, entity: Entity) {
        // On a monitor that shows it whole and full size already, there is nothing to step back for.
        if !self.config.animation.enabled || self.session_locked() || self.shown_whole_on(entity).is_some() {
            return self.go_to_window(entity);
        }
        self.sync_active_view();
        let output = self.glass_here();
        let Some(on) = self.outputs.index_of(&output) else { return self.go_to_window(entity) };
        let before = self.arriving.take().is_some_and(|a| a.from_glass);
        let from_glass = before || self.waits_from_glass(&output) || !self.glasses.shown(&output).is_empty();
        if let Some(raised) = self.fullscreen_on(&output) {
            self.step_out(raised);
        }
        self.clear_glass(&output);
        if !self.shows_whole(entity) {
            self.step_back_from(entity, on);
        }
        self.focus_entity(entity);
        self.arriving = Some(Arriving { window: entity, since: Instant::now(), output, from_glass });
    }

    /// The orb stays small between two windows that fill the screen.
    pub(crate) fn between_windows(&self, output: &str) -> bool {
        self.waits_from_glass(output) || self.arriving.as_ref().is_some_and(|a| a.from_glass && a.output == output)
    }

    pub(crate) fn tick_arriving(&mut self) {
        let Some(arriving) = self.arriving.as_ref().filter(|_| !self.familiar.drawer.is_open()) else { return };
        let window = arriving.window;
        let there = self.villages.has(window) && self.world.get::<&WaylandSurface>(window).is_ok_and(|s| !s.closing);
        if there && arriving.since.elapsed() < SHOWS_ITS_PLACE {
            return;
        }
        let Some(arriving) = self.arriving.take() else { return };
        if !self.may_be_moved() || self.session_locked() {
            return;
        }
        if !there {
            // It closed on the way: back to what you were doing.
            let last = self.glasses.get(&arriving.output).map(|glass| glass.last()).unwrap_or_default();
            if let Some(window) = self.last_used(&last).filter(|_| arriving.from_glass) {
                self.go_to_window(window);
            }
        } else if self.focused_entity() == Some(window) {
            self.go_to_window(window);
        }
    }

    /// The first few times a window fills the screen, a line says how to get out.
    pub(crate) fn hint_the_way_out(&mut self, output: &str) {
        let hints = &self.hints;
        if hints.stepped_back || hints.step_back_shown >= HINTS || self.session_locked() || self.familiar.choosing() {
            return;
        }
        if self.fullscreen_on(output).is_some() || self.orb_slot().is_none_or(|slot| slot.name() != output) {
            return;
        }
        let Some(hint) = self.keys_for("toggle_group").map(|keys| format!("{keys} to step back")) else { return };
        self.familiar.show_low_hint(&hint);
        self.hints.step_back_shown += 1;
        self.save_hints();
    }

    /// You know the way out now.
    pub(crate) fn learned_to_step_back(&mut self) {
        self.familiar.hide_hint();
        if !std::mem::replace(&mut self.hints.stepped_back, true) {
            self.save_hints();
        }
    }

    fn save_hints(&self) {
        let mut state = SessionState::load();
        state.hints = self.hints.clone();
        state.save();
    }
}
