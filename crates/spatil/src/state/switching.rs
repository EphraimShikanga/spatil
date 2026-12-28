//! Alt+Tab-style switching: you land on each candidate in turn.

use hecs::Entity;
use smithay::input::keyboard::ModifiersState;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use spatil_world::glass::Side;
use spatil_world::spring::critical_spring_step_scalar;
use spatil_world::switching::{Ending, Held, Owner, Switch, group_first, switch_order};

use crate::scene::components::{Lift, Popup, SteppedOut, Tethered, WaylandSurface};
use crate::state::SpatilState;

/// As far toward the viewer as a dragged window lifts.
pub const CANDIDATE_LIFT: f32 = 0.06;
const LIFT_STIFFNESS: f32 = 300.0;

pub(crate) fn held(mods: &ModifiersState) -> Held {
    Held { ctrl: mods.ctrl, alt: mods.alt, logo: mods.logo }
}

/// An open switch, and what was over the world here when it began: Esc brings it back.
pub struct Switching {
    pub session: Switch<Entity>,
    /// The output whose glass you're choosing on.
    output: String,
    /// The windows on it then.
    group: Vec<Entity>,
    fullscreen: Option<Entity>,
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
    fn keys_for(&self, action: &str) -> Option<&str> {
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
        if self.switching.is_none() {
            let place = self.wgpu_state.body.place();
            let here = self.village_here();
            let output = self.glass_here();
            let group = self.glasses.shown(&output);
            // Out in the open, the last window you used is the one to go back to.
            let at_one = here.is_some() || place.window.is_some() || !group.is_empty();
            let focused = self.focused_entity().filter(|_| at_one).map(|e| self.family_root(e));
            let Some(session) = Switch::begin(self.windows_to_choose_from(here, &group), focused, place, owner) else {
                return self.hint_other_villages();
            };
            let fullscreen = self.fullscreen_on(&output);
            self.switching = Some(Switching { session, output, group, fullscreen });
        }
        let Some(mut switching) = self.switching.take() else {
            return;
        };
        let step = switching.session.step(forward, |e| self.switch_candidate_alive(e));
        if let Some(step) = step {
            if let Some(left) = step.left.filter(|l| *l != step.entered) {
                self.set_lift(left, 0.0);
            }
            self.enter_candidate(&switching, step.entered);
        }
        self.switching = Some(switching);
    }

    /// One on the glass only takes the highlight. For any other the glass clears, so you can see
    /// it at its place.
    fn enter_candidate(&mut self, switching: &Switching, entity: Entity) {
        if let Some(raised) = switching.fullscreen.filter(|raised| self.is_fullscreen(*raised)) {
            self.step_out(raised);
        }
        let in_group = switching.group.contains(&entity);
        if in_group || self.on_glass(entity) {
            if !switching.group.is_empty() && self.glasses.shown(&switching.output).is_empty() {
                self.bring_back(switching);
                self.go_to_place(switching.session.start());
            }
            self.highlight(Some(entity));
            return;
        }
        self.highlight(None);
        self.step_back(&switching.output);
        self.set_lift(entity, CANDIDATE_LIFT);
        self.land_on(entity);
    }

    fn bring_back(&mut self, switching: &Switching) {
        self.glasses.come_back(&switching.output);
        self.settle_glass();
    }

    /// The window whose edge is lit in place of the one with the keyboard.
    fn highlight(&mut self, entity: Option<Entity>) {
        self.wgpu_state.highlight = entity.and_then(|e| self.world.get::<&WaylandSurface>(e).ok().map(|s| s.id.clone()));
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
        self.highlight(None);
        if let Some(candidate) = switching.session.candidate() {
            self.set_lift(candidate, 0.0);
        }
        let stepped_back = !switching.group.is_empty() && self.glasses.shown(&switching.output).is_empty();
        match switching.session.clone().end(commit, |e| self.switch_candidate_alive(e)) {
            Ending::Focus(window) => {
                self.take_up(window);
                // It came up on another output: this one keeps what it had.
                if stepped_back && self.glasses.shown(&switching.output).is_empty() {
                    self.bring_back(&switching);
                }
            }
            Ending::Return(place) => {
                if stepped_back {
                    self.bring_back(&switching);
                }
                self.go_to_place(place);
                if let Some(raised) = switching.fullscreen.filter(|raised| self.switch_candidate_alive(*raised)) {
                    self.go_fullscreen(raised, Some(switching.output));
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

    fn set_lift(&mut self, entity: Entity, target: f32) {
        if let Ok(mut lift) = self.world.get::<&mut Lift>(entity) {
            lift.target = target;
            return;
        }
        if target != 0.0 {
            let _ = self.world.insert_one(entity, Lift { amount: 0.0, velocity: 0.0, target });
        }
    }

    pub fn tick_switching(&mut self, dt_ms: f32) {
        if self.session_locked() && self.switching.is_some() {
            self.finish_switch(false);
        }
        let animate = self.config.animation.enabled;
        let dt = dt_ms / 1000.0;
        let mut settled = Vec::new();
        for (entity, lift) in self.world.query_mut::<&mut Lift>() {
            if animate {
                (lift.amount, lift.velocity) = critical_spring_step_scalar(lift.amount, lift.velocity, lift.target, LIFT_STIFFNESS, dt);
            } else {
                (lift.amount, lift.velocity) = (lift.target, 0.0);
            }
            if lift.target == 0.0 && lift.amount.abs() < 1e-4 && lift.velocity.abs() < 1e-3 {
                settled.push(entity);
            }
        }
        for entity in settled {
            let _ = self.world.remove_one::<Lift>(entity);
        }
    }
}

#[cfg(test)]
#[path = "../tests/state/switching.rs"]
mod tests;
