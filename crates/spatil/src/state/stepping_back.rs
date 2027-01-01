//! Stepping back: far enough from a window that its whole floor is in view.

use hecs::Entity;
use spatil_config::SessionState;
use spatil_world::landing::{self, Landing, Window};
use spatil_world::village::{Address, PLACES};

use crate::state::SpatilState;

/// How often a newcomer is told how to get out of a window that fills the screen.
const HINTS: u8 = 3;

impl SpatilState {
    /// The windows on `entity`'s floor; one that stands alone has only itself.
    fn floor_of(&self, entity: Entity) -> Vec<Entity> {
        match self.villages.address_of(entity) {
            Some(at) => (0..PLACES).filter_map(|place| self.villages.at(Address { place, ..at })).collect(),
            None => vec![entity],
        }
    }

    /// Every window standing in its place, but for `these`.
    pub(crate) fn standing_but(&self, these: &[Entity]) -> Vec<Window> {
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
            self.go_and_land(entity, landing, &window, self.travel());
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

    /// The first few times a window fills the screen, a line says how to get out.
    pub(crate) fn hint_the_way_out(&mut self, output: &str) {
        let hints = &self.hints;
        if hints.stepped_back || hints.step_back_shown >= HINTS || self.session_locked() || self.shell.choosing() || self.is_closing() {
            return;
        }
        if self.fullscreen_on(output).is_some() || self.orb_slot().is_none_or(|slot| slot.name() != output) {
            return;
        }
        let Some(hint) = self.keys_for("toggle_group").map(|keys| format!("{keys} to step back")) else { return };
        self.shell.show_low_hint(&hint);
        self.hints.step_back_shown += 1;
        self.save_hints();
    }

    /// You know the way out now.
    pub(crate) fn learned_to_step_back(&mut self) {
        self.shell.hide_hint();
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
