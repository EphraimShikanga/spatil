//! Alt+Tab: a tap goes straight to the last window; held, you step back and choose, and nothing
//! comes up to you until you let go.

use std::time::{Duration, Instant};

use hecs::Entity;
use smithay::input::keyboard::ModifiersState;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use spatil_world::glass::Side;
use spatil_world::switching::{Ending, Held, Owner, Switch, group_first, switch_order};

use crate::handlers::foreign_toplevel_list::title_and_app_id;
use crate::scene::components::{Popup, SteppedOut, Tethered, WaylandSurface};
use crate::state::SpatilState;
use crate::state::window_back::name_plate;

/// Held this long after its first press, a switch is a choice and no longer a tap.
const CHOOSING_AFTER: Duration = Duration::from_millis(200);
/// How long the windows you haven't chosen take to dim, and to brighten again.
const DIMS_MS: f32 = 150.0;

pub(crate) fn held(mods: &ModifiersState) -> Held {
    Held { ctrl: mods.ctrl, alt: mods.alt, logo: mods.logo }
}

/// An open switch, and what was over the world here when it began: Esc brings it back.
pub struct Switching {
    pub session: Switch<Entity>,
    since: Instant,
    /// You have stepped back to choose. Until then nothing has moved.
    choosing: bool,
    /// The output whose glass you're choosing on.
    output: String,
    /// The windows on it then.
    group: Vec<Entity>,
    fullscreen: Option<Entity>,
    /// The window you were at.
    at: Option<Entity>,
    /// One that was about to come up to you.
    coming: Option<Entity>,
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

    fn switch_candidate_alive(&self, entity: Entity) -> bool {
        self.world.get::<&WaylandSurface>(entity).is_ok_and(|s| !s.closing)
    }

    /// Between windows or between villages.
    pub fn switching(&self) -> bool {
        self.switching.is_some() || self.village_switch.is_some()
    }

    /// The open switch, for bug bundles: who owns it, the order and the candidate.
    pub fn switch_report(&self) -> serde_json::Value {
        let Some(switching) = &self.switching else { return serde_json::Value::Null };
        let id = |e: &Entity| self.world.get::<&WaylandSurface>(*e).ok().map(|s| s.window_id);
        serde_json::json!({
            "owner": match switching.session.owner {
                Owner::Keys(_) => "keys",
                Owner::Gesture => "gesture",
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
            self.familiar.show_hint(&hint);
        }
    }

    /// Steps the open switch, whoever owns it, or opens one owned by `owner`.
    pub fn switch_step(&mut self, forward: bool, owner: Owner) {
        if self.session_locked() || self.village_switch.is_some() {
            return;
        }
        let again = self.switching.is_some();
        if !again {
            self.sync_active_view();
            let place = self.wgpu_state.body.place();
            let here = self.village_here();
            let output = self.glass_here();
            let group = self.glasses.shown(&output);
            // Out in the open, the last window you used is the one to go back to.
            let at_one = here.is_some() || place.window.is_some() || !group.is_empty();
            let at = self.focused_entity().filter(|_| at_one).map(|e| self.family_root(e));
            let Some(session) = Switch::begin(self.windows_to_choose_from(here, &group), at, place, owner) else {
                return self.hint_other_villages();
            };
            let (fullscreen, coming) = (self.fullscreen_on(&output), self.arriving.take().map(|a| a.window));
            let since = Instant::now();
            self.switching = Some(Switching { session, since, choosing: false, output, group, fullscreen, at, coming });
        }
        let Some(mut switching) = self.switching.take() else {
            return;
        };
        switching.session.step(forward, |e| self.switch_candidate_alive(e));
        if again {
            self.show_candidate(&mut switching);
        }
        self.switching = Some(switching);
    }

    /// Lights the candidate up at its place. You move only if you can't see all of it from where
    /// you are; the first time, what is on the glass goes back and you step back with it.
    fn show_candidate(&mut self, switching: &mut Switching) {
        let Some(candidate) = switching.session.candidate() else { return };
        let Some(on) = self.outputs.index_of(&switching.output) else { return };
        let first = !std::mem::replace(&mut switching.choosing, true);
        if first {
            self.familiar.hide_hint();
            if let Some(raised) = switching.fullscreen.filter(|raised| self.is_fullscreen(*raised)) {
                self.step_out(raised);
            }
            self.clear_glass(&switching.output);
        }
        self.choose(Some((candidate, switching.session.candidates())));
        if !self.on_glass(candidate) {
            if !self.shows_whole(candidate) {
                self.step_back_from(candidate, on);
            }
        } else if let Some(at) = switching.at.filter(|at| first && !self.on_glass(*at)) {
            // It fills another monitor: only this one changes.
            self.step_back_from(at, on);
        }
    }

    /// Lights up the window you're choosing, of `among`, and puts its name under it.
    fn choose(&mut self, choice: Option<(Entity, &[Entity])>) {
        let Some((entity, among)) = choice else {
            self.wgpu_state.choosing = false;
            return;
        };
        let Ok(id) = self.world.get::<&WaylandSurface>(entity).map(|s| s.id.clone()) else { return };
        let name = self.name_among(entity, among);
        let label = name_plate(&name, &self.config.shell.font);
        self.wgpu_state.set_choice(id, &label);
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
        self.village_keys_released(mods);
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
        let cleared = |state: &Self| {
            switching.choosing && !switching.group.is_empty() && state.glasses.shown(&switching.output).is_empty()
        };
        match switching.session.clone().end(commit, |e| self.switch_candidate_alive(e)) {
            Ending::Focus(window) => {
                let elsewhere = self.on_glass(window) && switching.choosing;
                self.take_up(window);
                // It came up on another output: this one keeps what it had.
                if cleared(self) {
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
                if switching.choosing {
                    self.go_to_place(place);
                    if let Some(raised) = switching.fullscreen.filter(|raised| self.switch_candidate_alive(*raised)) {
                        self.go_fullscreen(raised, Some(switching.output));
                    }
                }
                if let Some(window) = switching.coming.filter(|w| self.switch_candidate_alive(*w)) {
                    self.go_to_window(window);
                }
            }
        }
    }

    /// Enter: the candidate joins the windows that were on the glass, and the switch is over.
    pub(crate) fn tile_candidate(&mut self) {
        let Some(switching) = &self.switching else { return };
        let (output, group) = (switching.output.clone(), switching.group.clone());
        let Some(window) = switching.session.candidate().filter(|w| !group.contains(w)) else {
            return self.finish_switch(true);
        };
        self.finish_switch(false);
        self.tile_beside(&output, window, Side::Right);
    }

    pub fn tick_switching(&mut self, dt_ms: f32) {
        if self.session_locked() && self.switching.is_some() {
            self.finish_switch(false);
        }
        if let Some(mut switching) = self.switching.take() {
            let gone = switching.session.candidate().is_some_and(|e| !self.switch_candidate_alive(e));
            if gone {
                switching.session.step(true, |e| self.switch_candidate_alive(e));
            }
            if switching.choosing && gone || !switching.choosing && switching.since.elapsed() >= CHOOSING_AFTER {
                self.show_candidate(&mut switching);
            }
            self.switching = Some(switching);
        }
        let step = if self.config.animation.enabled { dt_ms / DIMS_MS } else { 1.0 };
        let target = if self.wgpu_state.choosing { 1.0 } else { 0.0 };
        let dim = &mut self.wgpu_state.choice_dim;
        *dim += (target - *dim).clamp(-step, step);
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
