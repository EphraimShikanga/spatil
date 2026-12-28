//! Alt+Tab-style switching: you land on each candidate in turn.

use cgmath::Vector3;
use hecs::Entity;
use smithay::input::keyboard::ModifiersState;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use spatil_world::spring::critical_spring_step_scalar;
use spatil_world::switching::{Ending, Held, Owner, Switch, switch_order};

use crate::scene::components::{Lift, Minimized, Popup, Spring, SteppedOut, Tethered, Transform, WaylandSurface, WindowState};
use crate::state::SpatilState;

/// As far toward the viewer as a dragged window lifts.
pub const CANDIDATE_LIFT: f32 = 0.06;
const LIFT_STIFFNESS: f32 = 300.0;

pub(crate) fn held(mods: &ModifiersState) -> Held {
    Held { ctrl: mods.ctrl, alt: mods.alt, logo: mods.logo }
}

/// An open switch, and where a risen minimized candidate sinks back to.
pub struct Switching {
    pub session: Switch<Entity>,
    pub risen: Option<(Entity, Vector3<f32>)>,
    /// The raised window you left to look around; Esc brings it back.
    left: Option<(Entity, WindowState)>,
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
        let windows: Vec<(Entity, u32, Option<u64>)> = self
            .world
            .query::<(&WaylandSurface, Option<&Minimized>)>()
            .without::<&Popup>()
            .without::<&Tethered>()
            .iter()
            .filter(|(_, (s, _))| !s.closing)
            .map(|(entity, (s, minimized))| (entity, s.window_id, minimized.map(|m| m.order)))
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

    /// The windows of the village you are in, with any that has no place in the world; all of them
    /// where there is no village.
    fn windows_to_choose_from(&self, here: Option<u32>) -> Vec<Entity> {
        let mut order = self.window_order();
        if let Some(here) = here {
            order.retain(|window| self.villages.address_of(*window).is_none_or(|a| a.village == here));
        }
        order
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
            // Out in the open, the last window you used is the one to go back to.
            let at_one = here.is_some() || place.window.is_some();
            let focused = self.focused_entity().filter(|_| at_one).map(|e| self.family_root(e));
            let Some(session) = Switch::begin(self.windows_to_choose_from(here), focused, place, owner) else {
                return self.hint_other_villages();
            };
            self.switching = Some(Switching { session, risen: None, left: None });
        }
        let Some(mut switching) = self.switching.take() else {
            return;
        };
        let step = switching.session.step(forward, |e| self.switch_candidate_alive(e));
        if let Some(step) = step {
            if let Some(left) = step.left.filter(|l| *l != step.entered) {
                self.pass_candidate(&mut switching, left);
            }
            // It would hide the windows you're choosing from.
            if let Some((raised, state)) = self.raised_here() {
                self.step_out(raised);
                switching.left = Some((raised, state));
            }
            self.enter_candidate(&mut switching, step.entered);
        }
        self.switching = Some(switching);
    }

    fn enter_candidate(&mut self, switching: &mut Switching, entity: Entity) {
        self.set_lift(entity, CANDIDATE_LIFT);
        let saved = self.world.get::<&Minimized>(entity).ok().map(|m| m.pose.translation);
        if let Some(pose) = saved
            && switching.risen.is_none_or(|(e, _)| e != entity)
        {
            let sunk = self.world.get::<&Spring>(entity).map(|s| s.anchor).ok();
            let sunk = sunk.or_else(|| self.world.get::<&Transform>(entity).ok().map(|t| t.translation));
            if let Some(sunk) = sunk {
                switching.risen = Some((entity, sunk));
            }
            self.spring_to(entity, pose);
        }
        self.land_on(entity);
    }

    fn pass_candidate(&mut self, switching: &mut Switching, entity: Entity) {
        self.set_lift(entity, 0.0);
        if let Some((risen, sunk)) = switching.risen
            && risen == entity
        {
            switching.risen = None;
            if self.is_minimized(entity) {
                self.spring_to(entity, sunk);
            }
        }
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
        let Some(mut switching) = self.switching.take() else {
            return;
        };
        if let Some(candidate) = switching.session.candidate() {
            self.set_lift(candidate, 0.0);
        }
        let ending = switching.session.end(commit, |e| self.switch_candidate_alive(e));
        match ending {
            Ending::Focus(window) => {
                let was = switching.left.filter(|(left, _)| *left == window).map(|(_, state)| state);
                self.take_up(window, was);
            }
            Ending::Return(place) => {
                if let Some((risen, sunk)) = switching.risen.take()
                    && self.is_minimized(risen)
                {
                    self.spring_to(risen, sunk);
                }
                self.go_to_place(place);
                if let Some((left, state)) = switching.left
                    && self.switch_candidate_alive(left)
                {
                    self.raise_window(left, state);
                }
            }
        }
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
