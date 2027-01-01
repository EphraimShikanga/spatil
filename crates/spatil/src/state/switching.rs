//! Alt+Tab and Super+Tab: a tap goes straight to the last one; held, you step back and choose, and
//! nothing comes up to you until you let go.

use std::time::Instant;

use hecs::Entity;
use smithay::input::keyboard::ModifiersState;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
use spatil_world::body::Place;
use spatil_world::glass::Side;
use spatil_world::overlook::{Sight, look_over};
use spatil_world::scenery;
use spatil_world::switching::{Ending, Held, Owner, Switch, group_first, switch_order};
use spatil_world::village::{Address, PLACES};

use crate::shell::host::since_1970;
use crate::handlers::foreign_toplevel_list::title_and_app_id;
use crate::input::raycast::{cursor_ray, raycast_entity};
use crate::renderer::textures::Choice;
use crate::scene::components::{LastUsed, Popup, SteppedOut, Tethered, WaylandSurface};
use crate::redraw::Next;
use crate::state::SpatilState;
use crate::state::jobs::step_to;
use crate::state::window_back::name_plate;

/// How long the windows you haven't chosen take to dim, and to brighten again.
const DIMS_MS: f32 = 150.0;

pub(crate) fn held(mods: &ModifiersState) -> Held {
    Held { ctrl: mods.ctrl, alt: mods.alt, logo: mods.logo }
}

/// Somewhere to go: a workspace, or a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stop {
    Village(u32),
    Window(Entity),
}

/// What a switch is between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Between {
    /// The windows here.
    Windows,
    /// Workspaces, and the windows that stand alone.
    Workspaces,
}

/// An open switch, and what was over the world here when it began: Esc brings it back.
pub struct Switching {
    pub session: Switch<Stop>,
    between: Between,
    since: Instant,
    /// You have stepped back to choose. Until then nothing has moved.
    choosing: bool,
    /// Nothing moves while you choose: a row of names shows instead.
    by_name: bool,
    /// The output whose glass you're choosing on.
    output: String,
    /// The windows on it then.
    group: Vec<Entity>,
    fullscreen: Option<Entity>,
    /// The window you were at.
    at: Option<Entity>,
    /// The workspace you were in, or the window on its own that you were at.
    here: Option<Stop>,
}

impl Switching {
    pub fn choosing(&self) -> bool {
        self.choosing
    }
}

impl SpatilState {
    pub fn note_focus_for_switching(&mut self, root: Option<&WlSurface>) {
        let Some(id) = root.map(|s| s.id()) else {
            return;
        };
        let Some(entity) = self.world.query::<&WaylandSurface>().iter().find(|(_, s)| s.id == id).map(|(e, _)| e) else {
            return;
        };
        let window = self.family_root(entity);
        let world = &self.world;
        self.mru.retain(|e| *e != window && world.contains(*e));
        self.mru.insert(0, window);
        let _ = self.world.remove_one::<SteppedOut>(window);
        let _ = self.world.insert_one(window, LastUsed(since_1970().as_millis() as u64));
        if let Some(address) = self.villages.address_of(window) {
            self.villages.visit(address.village);
        }
    }

    /// Toplevels in switching order.
    pub fn window_order(&self) -> Vec<Entity> {
        let windows: Vec<(Entity, u32)> = self
            .world
            .query::<&WaylandSurface>()
            .without::<&Popup>()
            .without::<&Tethered>()
            .iter()
            .filter(|(_, s)| !s.closing)
            .map(|(entity, s)| (entity, s.window_id))
            .collect();
        switch_order(&self.mru, &windows)
    }

    fn still_there(&self, stop: Stop) -> bool {
        match stop {
            Stop::Village(number) => self.villages.village(number).is_some(),
            Stop::Window(window) => self.still_open(window),
        }
    }

    fn still_open(&self, window: Entity) -> bool {
        self.world.get::<&WaylandSurface>(window).is_ok_and(|s| !s.closing)
    }

    /// Between windows or between workspaces.
    pub fn switching(&self) -> bool {
        self.switching.is_some()
    }

    /// The window, or the workspace, that letting go would take you to.
    pub(crate) fn switch_candidate(&self) -> (Option<u32>, Option<u32>) {
        match self.switching.as_ref().and_then(|s| s.session.candidate()) {
            Some(Stop::Window(window)) => (self.world.get::<&WaylandSurface>(window).ok().map(|s| s.window_id), None),
            Some(Stop::Village(number)) => (None, Some(number)),
            None => (None, None),
        }
    }

    /// The open switch, for bug bundles: who owns it, the order and the candidate.
    pub fn switch_report(&self) -> serde_json::Value {
        let Some(switching) = &self.switching else { return serde_json::Value::Null };
        let id = |stop: &Stop| match stop {
            Stop::Window(window) => self.world.get::<&WaylandSurface>(*window).ok().map(|s| s.window_id.to_string()),
            Stop::Village(number) => Some(format!("workspace {number}")),
        };
        serde_json::json!({
            "owner": match switching.session.owner {
                Owner::Keys(_) => "keys",
                Owner::Gesture => "gesture",
                Owner::Picture => "picture",
            },
            "order": switching.session.candidates().iter().filter_map(id).collect::<Vec<_>>(),
            "choosing": switching.choosing(),
            "candidate": switching.session.candidate().as_ref().and_then(id),
        })
    }

    /// `focus_next` / `focus_prev`: opens a switch on the first press, steps on the next.
    pub fn switch_windows(&mut self, forward: bool, mods: &ModifiersState) {
        self.switch_step(forward, Owner::Keys(held(mods)));
    }

    /// `next_workspace` / `prev_workspace`: the same between workspaces.
    pub(crate) fn switch_villages(&mut self, forward: bool, mods: &ModifiersState) {
        self.step_switch(Between::Workspaces, forward, Owner::Keys(held(mods)));
    }

    /// Lights up what a picture could be of: first where you are, then everything else. False: there
    /// is nothing.
    pub(crate) fn begin_picking(&mut self, between: Between) -> bool {
        let Some(mut switching) = self.begin_switch(between, Owner::Picture) else { return false };
        switching.session.step(true, |stop| self.still_there(stop));
        self.show_candidate(&mut switching);
        self.switching = Some(switching);
        true
    }

    pub(crate) fn picked(&self) -> Option<Stop> {
        self.switching.as_ref()?.session.candidate().filter(|stop| self.still_there(*stop))
    }

    /// Lights up what is at `at` without moving you. False: nothing to choose is there.
    pub(crate) fn pick_at(&mut self, at: Point<f64, Logical>, between: Between) -> bool {
        let window = raycast_entity(self, at).map(|hit| self.family_root(self.window_entity(hit.entity)));
        let stop = match (between, window) {
            (Between::Windows, window) => window.map(Stop::Window),
            (Between::Workspaces, Some(window)) => self.villages.address_of(window).map(|a| Stop::Village(a.village)),
            (Between::Workspaces, None) => {
                let camera = self.outputs.at(at).map(|slot| slot.camera);
                let ray = cursor_ray(self, at);
                let name = ray.zip(camera).and_then(|(ray, camera)| self.wgpu_state.name_at(&ray, &camera, None));
                name.map(|(village, ..)| Stop::Village(village))
            }
        };
        let Some(stop) = stop else { return false };
        let Some(mut switching) = self.switching.take() else { return false };
        let before = switching.session.candidate();
        let there = switching.session.choose(stop);
        if there && before != Some(stop) {
            match switching.by_name {
                true => self.name_candidates(&switching.session),
                false => self.choose(Some((stop, &switching))),
            }
        }
        self.switching = Some(switching);
        there
    }

    /// The windows on the glass, then those of the village you are in, with any that has no place
    /// in the world; all of them where there is no village.
    fn windows_to_choose_from(&self, here: Option<u32>, group: &[Entity]) -> Vec<Entity> {
        let mut order = self.window_order();
        if let Some(here) = here {
            order.retain(|window| group.contains(window) || self.villages.address_of(*window).is_none_or(|a| a.village == here));
        }
        group_first(&order, group)
    }

    /// The keys bound to `action`, for a hint.
    pub(crate) fn keys_for(&self, action: &str) -> Option<&str> {
        self.config.keybindings.iter().filter(|(_, bound)| bound.trim() == action).map(|(keys, _)| keys.as_str()).min()
    }

    fn hint_other_villages(&mut self) {
        let others = self.villages.villages().len() + self.villages.alone().len() > 1;
        if let Some(keys) = self.keys_for("next_workspace").filter(|_| others) {
            let hint = format!("{keys} for other workspaces");
            self.shell.show_hint(&hint);
        }
    }

    /// Steps the open switch between windows, whoever owns it, or opens one owned by `owner`.
    pub fn switch_step(&mut self, forward: bool, owner: Owner) {
        self.step_switch(Between::Windows, forward, owner);
    }

    fn step_switch(&mut self, between: Between, forward: bool, owner: Owner) {
        if self.session_locked() || self.switching.as_ref().is_some_and(|s| s.between != between) {
            return;
        }
        if self.switching.is_some() {
            return self.step_on(forward);
        }
        let Some(mut switching) = self.begin_switch(between, owner) else {
            return;
        };
        switching.session.step(forward, |stop| self.still_there(stop));
        self.switching = Some(switching);
    }

    /// The next candidate of the open switch.
    pub(crate) fn step_on(&mut self, forward: bool) {
        let Some(mut switching) = self.switching.take() else { return };
        switching.session.step(forward, |stop| self.still_there(stop));
        self.show_candidate(&mut switching);
        self.switching = Some(switching);
    }

    fn begin_switch(&mut self, between: Between, owner: Owner) -> Option<Switching> {
        self.sync_active_view();
        let place = self.wgpu_state.body.place();
        let village = self.village_here();
        let output = self.glass_here();
        let group = self.glasses.shown(&output);
        // Out in the open, the last window you used is the one to go back to.
        let at_one = village.is_some() || place.window.is_some() || !group.is_empty();
        let at = self.focused_entity().filter(|_| at_one).map(|e| self.family_root(e));
        let alone = place.window.and_then(|id| self.entity_for_window_id(id)).filter(|e| self.villages.stand_of(*e).is_some());
        let here = village.map(Stop::Village).or(alone.map(Stop::Window));
        let session = match between {
            Between::Windows if owner == Owner::Picture => {
                let mut windows = self.windows_to_choose_from(village, &group);
                windows.extend(self.window_order().into_iter().filter(|w| !windows.contains(w)).collect::<Vec<_>>());
                Switch::begin(windows.into_iter().map(Stop::Window).collect(), None, place, owner)
            }
            Between::Workspaces if owner == Owner::Picture => {
                Switch::begin(self.villages.by_last_visit(None).into_iter().map(Stop::Village).collect(), None, place, owner)
            }
            Between::Windows => {
                let windows = self.windows_to_choose_from(village, &group).into_iter().map(Stop::Window).collect();
                Switch::begin(windows, at.map(Stop::Window), place, owner)
            }
            Between::Workspaces => Switch::begin(self.stops(village), here, place, owner),
        };
        let Some(session) = session else {
            match between {
                _ if owner == Owner::Picture => {}
                Between::Windows => self.hint_other_villages(),
                Between::Workspaces if here.is_some() => self.shell.show_hint("There is no other workspace"),
                Between::Workspaces => {}
            }
            return None;
        };
        let (fullscreen, since) = (self.fullscreen_on(&output), Instant::now());
        Some(Switching { session, between, since, choosing: false, by_name: self.config.reduced_motion(), output, group, fullscreen, at, here })
    }

    /// Every workspace by when you were last there, then the windows on their own in the same way.
    fn stops(&self, here: Option<u32>) -> Vec<Stop> {
        let alone = self.window_order().into_iter().filter(|window| self.villages.stand_of(*window).is_some());
        self.villages.by_last_visit(here).into_iter().map(Stop::Village).chain(alone.map(Stop::Window)).collect()
    }

    /// Lights the candidate up at its place. You move only if you can't see all of it from where
    /// you are; the first time, what is on the glass goes back and you step back with it.
    fn show_candidate(&mut self, switching: &mut Switching) {
        let Some(candidate) = switching.session.candidate() else { return };
        let Some(on) = self.outputs.index_of(&switching.output) else { return };
        let first = !std::mem::replace(&mut switching.choosing, true);
        if switching.by_name {
            return self.name_candidates(&switching.session);
        }
        if first {
            self.shell.hide_hint();
            if let Some(raised) = switching.fullscreen.filter(|raised| self.is_fullscreen(*raised)) {
                self.step_out(raised);
            }
            self.clear_glass(&switching.output);
        }
        self.choose(Some((candidate, switching)));
        let candidate = match (switching.between, candidate) {
            (Between::Windows, Stop::Window(window)) => window,
            _ => return self.look_over_stop(candidate, switching.here, on, first),
        };
        if !self.on_glass(candidate) {
            if !self.shows_whole(candidate) {
                self.step_back_from(candidate, on);
            }
        } else if let Some(at) = switching.at.filter(|at| first && !self.on_glass(*at)) {
            // It fills another monitor: only this one changes.
            self.step_back_from(at, on);
        }
    }

    /// Everything you can choose, in a row, by title or by a workspace's name.
    fn name_candidates(&mut self, session: &Switch<Stop>) {
        let title = |window: Entity| {
            let told = self.world.get::<&WaylandSurface>(window).ok().filter(|s| !s.closing).map(|s| title_and_app_id(&s.surface).0);
            told.map(|title| spatil_services::sanitize::sanitize(&title)).filter(|title| !title.is_empty())
        };
        let there: Vec<Stop> = session.candidates().iter().copied().filter(|stop| self.still_there(*stop)).collect();
        let names = there.iter().map(|stop| match stop {
            Stop::Window(window) => title(*window).unwrap_or_else(|| self.name_of_app(*window)),
            Stop::Village(_) => self.name_of_stop(*stop, &there),
        });
        let names: Vec<String> = names.collect();
        let chosen = there.iter().position(|stop| Some(*stop) == session.candidate()).unwrap_or(0);
        self.shell.show_choice(names, chosen);
    }

    /// Rises until all of `stop` is in view on output `on`, with where you were if there is room;
    /// after the first time, only if it isn't yet, and at the same height.
    fn look_over_stop(&mut self, stop: Stop, here: Option<Stop>, on: usize, first: bool) {
        let screens = self.screens();
        let (Some((sight, windows)), Some(screen)) = (self.sight_of(stop), screens.get(on)) else { return };
        let others = self.standing_but(&windows);
        let Some(from) = self.outputs.get(on).map(|slot| self.body_of(slot.name()).place().pose) else { return };
        if !first && sight.shows_whole(&from, &others, screen) {
            return;
        }
        let beside = here.filter(|here| *here != stop).and_then(|here| self.sight_of(here)).map(|(sight, _)| sight);
        let height = (!first).then_some(from.position.y);
        let travel = self.travel();
        if let Some(pose) = look_over(&sight, beside.as_ref(), &others, height, screen)
            && let Some(body) = self.body_on(on)
        {
            body.go(Place { pose, window: None }, travel);
        }
    }

    /// What there is to see of a stop, and its windows.
    pub(crate) fn sight_of(&self, stop: Stop) -> Option<(Sight, Vec<Entity>)> {
        let layout = self.layout();
        let number = match stop {
            Stop::Window(window) => {
                let heading = self.villages.stand_of(window)?.heading;
                return Some((Sight { windows: vec![self.landing_window(window)?], marks: Vec::new(), heading }, vec![window]));
            }
            Stop::Village(number) => number,
        };
        let used = self.used_in(number);
        let mut windows: Vec<_> = used.iter().filter_map(|window| self.landing_window(*window)).collect();
        if windows.is_empty() {
            windows.push(self.first_place(number)?);
        }
        let building = used.first().and_then(|window| self.villages.address_of(*window)).map_or(1, |a| a.building);
        let front = Address { village: number, building, floor: 0, place: PLACES / 2 };
        let heading = layout.site(&self.villages.square_of(front)?, front).heading;
        Some((Sight { windows, marks: scenery::stars(&layout, &self.villages, number), heading }, used))
    }

    /// Lights up what you're choosing, and puts its name under it.
    fn choose(&mut self, choice: Option<(Stop, &Switching)>) {
        let Some((stop, switching)) = choice else {
            self.wgpu_state.choosing = false;
            return;
        };
        let windows = match stop {
            Stop::Window(window) => vec![window],
            Stop::Village(number) => self.used_in(number),
        };
        let lit = windows.iter().filter_map(|w| Some(self.world.get::<&WaylandSurface>(*w).ok()?.id.clone())).collect();
        let choice = Choice {
            lit,
            village: match stop {
                Stop::Village(number) => Some(number),
                Stop::Window(_) => None,
            },
            below_all_on: (switching.between == Between::Workspaces).then(|| switching.output.clone()),
        };
        let name = self.name_of_stop(stop, switching.session.candidates());
        let label = name_plate(&name, &self.config.shell.font, self.config.seeing.size);
        self.wgpu_state.set_choice(choice, &label);
    }

    fn bring_back(&mut self, switching: &Switching) {
        self.glasses.come_back(&switching.output);
        self.settle_glass();
    }

    /// After every key: once the binding's modifiers are all up, a key-owned switch commits.
    pub fn switch_keys_released(&mut self, mods: &ModifiersState) {
        if self.switching.as_ref().is_some_and(|s| s.session.owner.ends_on_keys(&held(mods))) {
            self.finish_switch(true);
        }
    }

    /// The fingers lifted (commit) or the gesture was cancelled: ends a gesture-owned switch.
    pub fn switch_gesture_ended(&mut self, cancelled: bool) {
        if self.switching.as_ref().is_some_and(|s| s.session.owner.ends_on_lift()) {
            self.finish_switch(!cancelled);
        }
    }

    pub fn finish_switch(&mut self, commit: bool) {
        let Some(switching) = self.switching.take() else {
            return;
        };
        self.choose(None);
        self.shell.hide_choice();
        let moved = switching.choosing && !switching.by_name;
        let cleared = |state: &Self| {
            moved && !switching.group.is_empty() && state.glasses.shown(&switching.output).is_empty()
        };
        match switching.session.clone().end(commit, |stop| self.still_there(stop)) {
            Ending::Focus(stop) => {
                let window = match stop {
                    Stop::Window(window) => Some(window),
                    Stop::Village(number) => self.used_in(number).first().copied(),
                };
                let elsewhere = moved && window.is_some_and(|window| self.on_glass(window));
                match stop {
                    Stop::Window(window) => self.take_up(window),
                    Stop::Village(number) => self.go_to_village(number),
                }
                // It came up on another output: this one keeps what it had.
                if cleared(self) && window.is_some() {
                    self.bring_back(&switching);
                }
                if elsewhere {
                    self.go_to_place(switching.session.start());
                }
            }
            Ending::Return(place) => {
                if cleared(self) {
                    self.bring_back(&switching);
                }
                if moved {
                    self.go_to_place(place);
                    if let Some(raised) = switching.fullscreen.filter(|raised| self.still_open(*raised)) {
                        self.go_fullscreen(raised, Some(switching.output));
                    }
                }
            }
        }
    }

    /// Enter: the candidate joins the windows that were on the glass, and the switch is over. A
    /// workspace is gone to.
    pub(crate) fn tile_candidate(&mut self) {
        let Some(switching) = &self.switching else { return };
        let (output, group) = (switching.output.clone(), switching.group.clone());
        let window = match switching.session.candidate() {
            Some(Stop::Window(window)) if switching.between == Between::Windows && !group.contains(&window) => window,
            _ => return self.finish_switch(true),
        };
        self.finish_switch(false);
        self.tile_beside(&output, window, Side::Right);
    }

    pub fn tick_switching(&mut self, dt_ms: f32) -> Next {
        let mut next = Next::Rest;
        if self.session_locked() && self.switching.is_some() {
            self.finish_switch(false);
        }
        if let Some(mut switching) = self.switching.take() {
            let gone = switching.session.candidate().is_some_and(|stop| !self.still_there(stop));
            if gone {
                switching.session.step(true, |stop| self.still_there(stop));
            }
            if switching.choosing && gone || !switching.choosing && switching.since.elapsed().as_secs_f32() * 1000.0 >= self.config.input.hold_ms {
                self.show_candidate(&mut switching);
            }
            if !switching.choosing {
                next = Next::At(switching.since + std::time::Duration::from_secs_f32(self.config.input.hold_ms.max(0.0) / 1000.0));
            }
            self.switching = Some(switching);
        }
        let step = if self.config.animation.enabled { dt_ms / DIMS_MS } else { 1.0 };
        let target = if self.wgpu_state.choosing { 1.0 } else { 0.0 };
        next.or(Next::moving(step_to(&mut self.wgpu_state.choice_dim, target, step)))
    }

    fn name_of_stop(&self, stop: Stop, among: &[Stop]) -> String {
        match stop {
            Stop::Village(number) => self.villages.village(number).map_or_else(String::new, |v| v.name()),
            Stop::Window(window) => {
                let others = among.iter().filter_map(|stop| match stop {
                    Stop::Window(window) => Some(*window),
                    Stop::Village(_) => None,
                });
                self.name_among(window, &others.collect::<Vec<_>>())
            }
        }
    }

    /// What tells it apart from the others you can choose: its app's name, or its title if several
    /// are of that app.
    fn name_among(&self, entity: Entity, among: &[Entity]) -> String {
        let told = |e: Entity| self.world.get::<&WaylandSurface>(e).ok().filter(|s| !s.closing).map(|s| title_and_app_id(&s.surface));
        let (title, app) = told(entity).unwrap_or_default();
        let title = spatil_services::sanitize::sanitize(&title);
        let alike = among.iter().any(|e| *e != entity && told(*e).is_some_and(|(_, other)| other == app));
        if alike && !title.is_empty() { title } else { self.name_of_app(entity) }
    }
}

#[cfg(test)]
#[path = "../tests/state/switching.rs"]
mod tests;
