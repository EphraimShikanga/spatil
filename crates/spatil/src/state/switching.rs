//! Alt+Tab-style switching: the camera frames each candidate in turn.

use cgmath::Vector3;
use hecs::Entity;
use smithay::input::keyboard::ModifiersState;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use spatil_world::camera_controller::CameraPose;
use spatil_world::spring::critical_spring_step_scalar;

use crate::scene::components::{Lift, Maximized, Minimized, Popup, Spring, Tethered, Transform, WaylandSurface};
use crate::state::SpatilState;
use crate::state::window_state::minimized_last;

/// As far toward the viewer as a dragged window lifts.
pub const CANDIDATE_LIFT: f32 = 0.06;
const LIFT_STIFFNESS: f32 = 300.0;

/// Windows by recency (never-focused ones after, by id), then the minimized ones.
pub fn switch_order<T: Copy + PartialEq>(mru: &[T], windows: &[(T, u32, Option<u64>)]) -> Vec<T> {
    let mut sorted: Vec<&(T, u32, Option<u64>)> = windows.iter().collect();
    sorted.sort_by_key(|(w, id, _)| (mru.iter().position(|m| m == w).unwrap_or(usize::MAX), *id));
    let entries: Vec<(T, Option<u64>)> = sorted.into_iter().map(|(w, _, order)| (*w, *order)).collect();
    minimized_last(&entries)
}

/// The modifiers that keep a switch open: those of the binding that started it, but Shift.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub ctrl: bool,
    pub alt: bool,
    pub logo: bool,
}

impl Held {
    pub fn of(mods: &ModifiersState) -> Self {
        Self { ctrl: mods.ctrl, alt: mods.alt, logo: mods.logo }
    }

    pub fn still(&self, mods: &ModifiersState) -> bool {
        (self.ctrl && mods.ctrl) || (self.alt && mods.alt) || (self.logo && mods.logo)
    }
}

/// Who opened a switch, and so who may end it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Keys(Held),
    Gesture,
}

impl Owner {
    pub fn ends_on_keys(&self, mods: &ModifiersState) -> bool {
        matches!(self, Owner::Keys(held) if !held.still(mods))
    }

    pub fn ends_on_lift(&self) -> bool {
        *self == Owner::Gesture
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step<T> {
    pub left: Option<T>,
    pub entered: T,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ending<T> {
    Focus(T),
    Return(CameraPose),
}

#[derive(Debug, Clone)]
pub struct Switch<T> {
    candidates: Vec<T>,
    index: Option<usize>,
    stepped: bool,
    start: CameraPose,
    pub owner: Owner,
}

impl<T: Copy + PartialEq> Switch<T> {
    /// `None` when there is nothing to switch to but the focused window.
    pub fn begin(order: Vec<T>, focused: Option<T>, start: CameraPose, owner: Owner) -> Option<Self> {
        if !order.iter().any(|w| Some(*w) != focused) {
            return None;
        }
        let index = focused.and_then(|f| order.iter().position(|w| *w == f));
        Some(Self { candidates: order, index, stepped: false, start, owner })
    }

    pub fn candidate(&self) -> Option<T> {
        self.stepped.then(|| self.index.map(|i| self.candidates[i])).flatten()
    }

    pub fn candidates(&self) -> &[T] {
        &self.candidates
    }

    /// The next live candidate either way, wrapping; `None` once every candidate is gone.
    pub fn step(&mut self, forward: bool, alive: impl Fn(T) -> bool) -> Option<Step<T>> {
        let n = self.candidates.len();
        let left = self.candidate();
        let mut index = self.index;
        for _ in 0..n {
            let next = match (index, forward) {
                (None, true) => 0,
                (None, false) => n - 1,
                (Some(i), true) => (i + 1) % n,
                (Some(i), false) => (i + n - 1) % n,
            };
            index = Some(next);
            if alive(self.candidates[next]) {
                self.index = index;
                self.stepped = true;
                return Some(Step { left, entered: self.candidates[next] });
            }
        }
        None
    }

    pub fn end(self, commit: bool, alive: impl Fn(T) -> bool) -> Ending<T> {
        match self.candidate() {
            Some(candidate) if commit && alive(candidate) => Ending::Focus(candidate),
            _ => Ending::Return(self.start),
        }
    }
}

/// An open switch, and where a risen minimized candidate sinks back to.
pub struct Switching {
    pub session: Switch<Entity>,
    pub risen: Option<(Entity, Vector3<f32>)>,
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

    pub fn switching(&self) -> bool {
        self.switching.is_some()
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
        self.switch_step(forward, Owner::Keys(Held::of(mods)));
    }

    /// Steps the open switch, whoever owns it, or opens one owned by `owner`.
    pub fn switch_step(&mut self, forward: bool, owner: Owner) {
        if self.session_locked() {
            return;
        }
        if self.switching.is_none() {
            let pose = self.wgpu_state.camera_controller.pose();
            let focused = self.focused_entity();
            let Some(session) = Switch::begin(self.window_order(), focused, pose, owner) else {
                return;
            };
            self.switching = Some(Switching { session, risen: None });
        }
        let Some(mut switching) = self.switching.take() else {
            return;
        };
        let step = switching.session.step(forward, |e| self.switch_candidate_alive(e));
        if let Some(step) = step {
            if let Some(left) = step.left.filter(|l| *l != step.entered) {
                self.pass_candidate(&mut switching, left);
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
        self.frame_candidate(entity, saved);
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

    // A maximized window is 1:1 only under the pose it was maximized from.
    fn frame_candidate(&mut self, entity: Entity, minimized_at: Option<Vector3<f32>>) {
        if let Ok(maximized) = self.world.get::<&Maximized>(entity) {
            self.wgpu_state.camera_controller.set_pose(maximized.camera);
            return;
        }
        let centre = minimized_at.or_else(|| self.world.get::<&Transform>(entity).ok().map(|t| t.translation));
        if let Some(centre) = centre {
            let shift = self.pointer_slice_shift();
            self.wgpu_state.camera_controller.look_at(centre - shift);
        }
    }

    /// How far the look-at point sits from what it frames so that it lands in the middle of
    /// the pointer's output rather than the primary's.
    fn pointer_slice_shift(&self) -> Vector3<f32> {
        use cgmath::InnerSpace;
        let Some(here) = self.outputs.at(self.pointer_location).map(|s| s.name().to_string()) else {
            return Vector3::new(0.0, 0.0, 0.0);
        };
        let (_, [cx, cy]) = self.output_slice(&here);
        let camera = self.wgpu_state.settled_camera(self.config.scene_graph.scene_mode());
        let forward = camera.forward();
        let right = forward.cross(camera.up).normalize();
        let up = right.cross(forward);
        let distance = (camera.target - camera.eye).magnitude();
        (right * cx + up * cy) * distance
    }

    /// After every key: once the binding's modifiers are all up, a key-owned switch commits.
    pub fn switch_keys_released(&mut self, mods: &ModifiersState) {
        if self.switching.as_ref().is_some_and(|s| s.session.owner.ends_on_keys(mods)) {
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
        let Some(mut switching) = self.switching.take() else {
            return;
        };
        if let Some(candidate) = switching.session.candidate() {
            self.set_lift(candidate, 0.0);
        }
        let ending = switching.session.end(commit, |e| self.switch_candidate_alive(e));
        match ending {
            Ending::Focus(window) => {
                if let Some((other, _)) = self.modal_window()
                    && other != window
                {
                    self.return_to_ambient(other);
                }
                if !self.restore_window(window) {
                    self.focus_entity(window);
                }
            }
            Ending::Return(pose) => {
                if let Some((risen, sunk)) = switching.risen.take()
                    && self.is_minimized(risen)
                {
                    self.spring_to(risen, sunk);
                }
                self.wgpu_state.camera_controller.set_pose(pose);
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
