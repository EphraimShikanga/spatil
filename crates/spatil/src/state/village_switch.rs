//! Going to a village: the last one, one chosen from a row of names, or one by number.

use hecs::Entity;
use smithay::input::keyboard::ModifiersState;
use spatil_config::Direction;
use spatil_world::body::Place;
use spatil_world::landing;
use spatil_world::switching::{Ending, Owner, Switch};
use spatil_world::village::{Address, Destination};

use crate::scene::components::{SteppedOut, WindowState};
use crate::state::SpatilState;
use crate::state::switching::held;

/// Held this long, one press shows the row too.
const ROW_AFTER_MS: f32 = 400.0;

pub struct VillageSwitch {
    session: Switch<u32>,
    held_ms: f32,
    /// The row of names is showing.
    row: bool,
}

impl SpatilState {
    /// `next_village` / `prev_village`: picks one on the first press, the next one on each after.
    /// You go once the keys are up.
    pub(crate) fn switch_villages(&mut self, forward: bool, mods: &ModifiersState) {
        if self.session_locked() || self.switching.is_some() {
            return;
        }
        let row = self.village_switch.is_some();
        if !row {
            let here = self.village_here();
            let order = self.villages.by_last_visit(here);
            let place = self.wgpu_state.body.place();
            let Some(session) = Switch::begin(order, here, place, Owner::Keys(held(mods))) else {
                if here.is_some() {
                    self.familiar.show_hint("This is the only village");
                }
                return;
            };
            self.village_switch = Some(VillageSwitch { session, held_ms: 0.0, row });
        }
        let villages = &self.villages;
        if let Some(switch) = &mut self.village_switch {
            switch.session.step(forward, |n| villages.village(n).is_some());
            switch.row |= row;
        }
        self.show_village_row();
    }

    fn show_village_row(&mut self) {
        let Some(switch) = self.village_switch.as_ref().filter(|s| s.row) else { return };
        let (order, chosen) = (switch.session.candidates(), switch.session.candidate());
        let names = order.iter().map(|n| self.villages.village(*n).map_or_else(String::new, |v| v.name())).collect();
        let chosen = order.iter().position(|n| Some(*n) == chosen).unwrap_or(0);
        self.familiar.show_choice(names, chosen);
    }

    pub(crate) fn tick_village_switch(&mut self, dt_ms: f32) {
        if self.session_locked() && self.village_switch.is_some() {
            self.finish_village_switch(false);
        }
        if let Some(switch) = self.village_switch.as_mut().filter(|s| !s.row) {
            switch.held_ms += dt_ms;
            if switch.held_ms >= ROW_AFTER_MS {
                switch.row = true;
                self.show_village_row();
            }
        }
    }

    pub(crate) fn village_keys_released(&mut self, mods: &ModifiersState) {
        if self.village_switch.as_ref().is_some_and(|s| s.session.owner.ends_on_keys(&held(mods))) {
            self.finish_village_switch(true);
        }
    }

    pub(crate) fn finish_village_switch(&mut self, commit: bool) {
        let Some(switch) = self.village_switch.take() else { return };
        self.familiar.hide_choice();
        if let Ending::Focus(number) = switch.session.end(commit, |n| self.villages.village(n).is_some()) {
            self.go_to_village(number);
        }
    }

    /// To the window you last used there, or to where its first one will stand.
    pub(crate) fn go_to_village(&mut self, number: u32) {
        if self.session_locked() {
            return;
        }
        if self.villages.village(number).is_none() {
            return self.familiar.show_hint(&format!("There is no village {number}"));
        }
        let there = |window: &Entity| self.villages.address_of(*window).is_some_and(|a| a.village == number);
        let last = self.window_order().into_iter().find(there);
        if let Some((raised, _)) = self.raised_here() {
            if last == Some(raised) {
                return;
            }
            self.step_out(raised);
        }
        match last {
            Some(window) => {
                self.land_on(window);
                self.take_up(window, None);
            }
            None => self.go_to_empty_village(number),
        }
        self.villages.visit(number);
    }

    fn go_to_empty_village(&mut self, number: u32) {
        let layout = self.layout();
        let first = Address { village: number, building: 1, floor: 0, place: 1 };
        let Some(square) = self.villages.square_of(first) else { return };
        let window = layout.window(&layout.site(&square, first), layout.main, 1.0 / crate::scene::WORLD_SCALE);
        let screens = self.screens();
        let on = self.outputs.index_at(self.pointer_location).unwrap_or(0);
        if on < screens.len() {
            let pose = landing::land(&window, &screens, on, self.wgpu_state.family()).pose;
            self.go_to_place(Place { pose, window: None });
            self.drop_focus();
        }
    }

    /// Gives a window you are at the keyboard, back in the state it was in.
    pub(crate) fn take_up(&mut self, window: Entity, was: Option<WindowState>) {
        let stepped_out = self.world.satisfies::<&SteppedOut>(window).unwrap_or(false);
        if let Some(state) = was.or_else(|| stepped_out.then_some(WindowState::Fullscreen)) {
            self.raise_window(window, state);
        } else if !self.restore_window(window) {
            self.focus_entity(window);
        }
    }

    /// Goes to the window on that side of the one you're at, or on the floor above or below.
    pub(crate) fn focus_in_direction(&mut self, direction: Direction) {
        if self.world_is_modal() {
            return;
        }
        let here = self.whereabouts(&self.wgpu_state.body.place(), self.pointer_ahead());
        let Destination::Place(here) = here else { return };
        let focused = self.focused_entity().map(|e| self.family_root(e)).and_then(|e| self.villages.address_of(e));
        let from = focused.filter(|a| a.village == here.village).unwrap_or(here);
        let next = self.villages.neighbour(from, direction, |window| !self.is_minimized(window));
        if let Some(next) = next {
            self.go_to_window(next);
        }
    }

    /// Puts a window in a village, at `spot` (building, floor and place) or the next free place.
    /// A village that isn't there yet starts near you. False if there is no such place.
    pub(crate) fn settle_in(&mut self, entity: Entity, village: u32, spot: Option<(u32, u8, u8)>) -> bool {
        use spatil_world::village::{FLOORS, PLACES};
        if village == 0 || spot.is_some_and(|(building, floor, place)| building == 0 || floor >= FLOORS || place >= PLACES) {
            return false;
        }
        if self.villages.village(village).is_none() {
            let layout = self.layout();
            let pose = self.wgpu_state.body.place().pose;
            let square = layout.square_facing(pose.position + pose.forward() * layout.distance, pose.heading);
            let floor = spot.map_or(0, |(_, floor, _)| floor);
            if !self.settle_at(entity, Destination::Land { square, floor, number: Some(village) }) {
                return false;
            }
            if spot.is_none() {
                return true;
            }
        }
        let to = match spot {
            Some((building, floor, place)) => Address { village, building, floor, place },
            None if self.villages.address_of(entity).is_some_and(|a| a.village == village) => return true,
            None => {
                let building = self.villages.buildings(village).first().copied().unwrap_or(1);
                self.villages.next_free(Address { village, building, floor: 0, place: PLACES / 2 }, &[0])
            }
        };
        self.settle_at(entity, Destination::Place(to))
    }
}
