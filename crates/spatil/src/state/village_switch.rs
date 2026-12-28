//! Going to a workspace or a window on its own: the last one, one from a row of names, or by number.

use hecs::Entity;
use smithay::input::keyboard::ModifiersState;
use spatil_config::Direction;
use spatil_world::body::Place;
use spatil_world::landing;
use spatil_world::switching::{Ending, Owner, Switch};
use spatil_world::village::{Address, Destination, Square};

use crate::scene::components::{SteppedOut, WindowState};
use crate::state::SpatilState;
use crate::state::switching::held;

/// Held this long, one press shows the row too.
const ROW_AFTER_MS: f32 = 400.0;

/// Somewhere to go: a workspace, or a window that stands on its own.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stop {
    Village(u32),
    Window(Entity),
}

pub struct VillageSwitch {
    session: Switch<Stop>,
    held_ms: f32,
    /// The row of names is showing.
    row: bool,
}

impl SpatilState {
    /// `next_workspace` / `prev_workspace`: picks one on the first press, the next one on each after.
    /// You go once the keys are up.
    pub(crate) fn switch_villages(&mut self, forward: bool, mods: &ModifiersState) {
        if self.session_locked() || self.switching.is_some() {
            return;
        }
        let row = self.village_switch.is_some();
        if !row {
            let place = self.wgpu_state.body.place();
            let village = self.village_here();
            let alone = place.window.and_then(|id| self.entity_for_window_id(id)).filter(|e| self.villages.stand_of(*e).is_some());
            let here = village.map(Stop::Village).or(alone.map(Stop::Window));
            let Some(session) = Switch::begin(self.stops(village), here, place, Owner::Keys(held(mods))) else {
                if here.is_some() {
                    self.familiar.show_hint("There is no other workspace");
                }
                return;
            };
            self.village_switch = Some(VillageSwitch { session, held_ms: 0.0, row });
        }
        if let Some(mut switch) = self.village_switch.take() {
            switch.session.step(forward, |stop| self.still_there(stop));
            switch.row |= row;
            self.village_switch = Some(switch);
        }
        self.show_village_row();
    }

    /// Every workspace by when you were last there, then the windows on their own in the same way.
    fn stops(&self, here: Option<u32>) -> Vec<Stop> {
        let alone = self.window_order().into_iter().filter(|window| self.villages.stand_of(*window).is_some());
        self.villages.by_last_visit(here).into_iter().map(Stop::Village).chain(alone.map(Stop::Window)).collect()
    }

    fn still_there(&self, stop: Stop) -> bool {
        match stop {
            Stop::Village(number) => self.villages.village(number).is_some(),
            Stop::Window(window) => self.villages.has(window),
        }
    }

    fn stop_name(&self, stop: Stop) -> String {
        match stop {
            Stop::Village(number) => self.villages.village(number).map_or_else(String::new, |v| v.name()),
            Stop::Window(window) => self.name_of_app(window),
        }
    }

    fn show_village_row(&mut self) {
        let Some(switch) = self.village_switch.as_ref().filter(|s| s.row) else { return };
        let (order, chosen) = (switch.session.candidates(), switch.session.candidate());
        let names = order.iter().map(|stop| self.stop_name(*stop)).collect();
        let chosen = order.iter().position(|stop| Some(*stop) == chosen).unwrap_or(0);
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
        match switch.session.end(commit, |stop| self.still_there(stop)) {
            Ending::Focus(Stop::Village(number)) => self.go_to_village(number),
            Ending::Focus(Stop::Window(window)) => self.go_to_window(window),
            Ending::Return(_) => {}
        }
    }

    /// To the window you last used there, or to where its first one will stand.
    pub(crate) fn go_to_village(&mut self, number: u32) {
        if self.session_locked() {
            return;
        }
        if self.villages.village(number).is_none() {
            return self.familiar.show_hint(&format!("There is no workspace {number}"));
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
        let Some(here) = self.address_at(&self.wgpu_state.body.place(), self.pointer_ahead()) else { return };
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
            let square = Square::facing(layout.on_land(pose.position + pose.forward() * layout.distance), pose.heading);
            let floor = spot.map_or(0, |(_, floor, _)| floor);
            if !self.settle_at(entity, Destination::Village { number: village, square, floor }) {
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
