//! Going to a workspace, to a window you left, or to the one beside it; and settling windows in one.

use hecs::Entity;
use spatil_config::Direction;
use spatil_world::body::{Place, Travel};
use spatil_world::landing::{self, Window};
use spatil_world::village::{Address, Destination, Square};

use crate::scene::components::SteppedOut;
use crate::state::SpatilState;

impl SpatilState {
    /// To the window you last used there, or to where its first one will stand.
    pub(crate) fn go_to_village(&mut self, number: u32) {
        if self.session_locked() {
            return;
        }
        if self.villages.village(number).is_none() {
            return self.familiar.show_hint(&format!("There is no workspace {number}"));
        }
        let last = self.used_in(number).first().copied();
        if last.is_some() && last == self.fullscreen_here() {
            return;
        }
        match last {
            Some(window) => self.take_up(window),
            None => self.go_to_empty_village(number),
        }
        self.villages.visit(number);
    }

    /// A village's windows, the one you used last first.
    pub(crate) fn used_in(&self, village: u32) -> Vec<Entity> {
        let there = |window: &Entity| self.villages.address_of(*window).is_some_and(|a| a.village == village);
        self.window_order().into_iter().filter(there).collect()
    }

    /// Where the first window of an empty village will stand, as large as the main monitor.
    pub(crate) fn first_place(&self, village: u32) -> Option<Window> {
        let layout = self.layout();
        let first = Address { village, building: 1, floor: 0, place: 1 };
        let site = layout.site(&self.villages.square_of(first)?, first);
        Some(layout.window(&site, layout.main, 1.0 / crate::scene::WORLD_SCALE))
    }

    fn go_to_empty_village(&mut self, number: u32) {
        let Some(window) = self.first_place(number) else { return };
        if let Some(raised) = self.fullscreen_here() {
            self.step_out(raised);
        }
        self.clear_glass_here();
        let screens = self.screens();
        let on = self.outputs.index_at(self.pointer_location).unwrap_or(0);
        if on < screens.len() {
            let pose = landing::land(&window, &screens, on, self.wgpu_state.family()).pose;
            self.go_to_place(Place { pose, window: None });
            self.drop_focus();
        }
    }

    /// Goes to a window you left, back in the state it was in.
    pub(crate) fn take_up(&mut self, window: Entity) {
        self.take_up_by(window, self.travel());
    }

    pub(crate) fn take_up_by(&mut self, window: Entity, travel: Travel) {
        let fullscreen = self.world.satisfies::<&SteppedOut>(window).unwrap_or(false);
        self.go_to_window_by(window, None, travel);
        if fullscreen {
            self.go_fullscreen(window, None);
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
        let next = self.villages.neighbour(from, direction, |_| true);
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
