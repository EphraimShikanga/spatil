//! A window in your hands: it goes where you go, and is put down in a place.

use std::time::{Duration, Instant};

use cgmath::{InnerSpace, Matrix, Quaternion, Rad, Rotation3, Vector3, Zero};
use hecs::Entity;
use smithay::input::keyboard::ModifiersState;
use smithay::utils::{Logical, Point};
use spatil_config::{Direction, Modifier};
use spatil_world::body::{FLOOR_GAP, Family};
use spatil_world::landing::Window;
use spatil_world::village::{Address, Destination, FLOORS, Villages};

use crate::input::raycast::raycast_entity;
use crate::scene::animation::Tween;
use crate::scene::components::{Spring, Transform, Velocity, WaylandSurface};
use crate::state::SpatilState;

pub const BTN_LEFT: u32 = 0x110;
pub const BTN_RIGHT: u32 = 0x111;
pub const BTN_MIDDLE: u32 = 0x112;

/// How far toward you a grabbed window lifts, in world units.
const HOVER_LIFT: f32 = 0.06;
/// As near as you can pull one.
const NEAREST: f32 = 0.3;

/// Anything faster is a stalled frame, not intent.
const MAX_THROW_SPEED: f32 = 12.0;
/// Slower than this when let go, in world units per second, is put down rather than thrown.
const THROWN: f32 = 1.5;
/// Held still this long, it is put down however fast it came.
const AT_REST: Duration = Duration::from_millis(100);

/// Pointer travel (host px) under which a press is still a tap.
pub const TAP_SLOP: f64 = 6.0;

/// This near a side of the monitors, in pixels, is pushing against it.
const EDGE: f64 = 2.0;
/// How fast that turns you, in radians per second, and how many seconds it takes to get there.
const TURNS: f32 = 1.4;
const TURNS_AFTER: f32 = 0.4;
/// Held at the top or the bottom this many seconds, you go up or down a floor.
const FLOOR_AFTER: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragKind {
    Plane,
    Depth,
}

pub struct Drag {
    pub kind: DragKind,
    pub entity: Entity,
    /// Started by the client's `xdg_toplevel.move`, so it lives in a pointer grab.
    pub client: bool,
    cursor: Point<f64, Logical>,
    /// How far ahead of you the point you hold it by is.
    depth: f32,
    /// From there to its middle: along your right, up and backwards.
    grip: Vector3<f32>,
    /// How it is turned from the way you face.
    rotation: Quaternion<f32>,
    velocity: Vector3<f32>,
    last_move: Instant,
    /// Where it would stand if you let go. None for a dialog.
    lands: Option<Destination<Entity>>,
    /// The floor it would stand on, and the one you are on.
    floor: u8,
    level: u8,
    /// You walked, turned or changed floor with it.
    carried: bool,
    /// Seconds against the left or right side, and against the top or bottom.
    against: [f32; 2],
}

pub(crate) fn held(modifier: Modifier, mods: &ModifiersState) -> bool {
    match modifier {
        Modifier::Ctrl => mods.ctrl,
        Modifier::Alt => mods.alt,
        Modifier::Shift => mods.shift,
        Modifier::Logo => mods.logo,
    }
}

impl Drag {
    /// Pulls it nearer by so much, or pushes it away.
    fn push(&mut self, nearer: f32) {
        self.depth = (self.depth - nearer).max(NEAREST);
    }
}

impl SpatilState {
    fn modifier_held(&self, modifier: Modifier) -> bool {
        self.seat
            .get_keyboard()
            .is_some_and(|keyboard| held(modifier, &keyboard.modifier_state()))
    }

    pub fn world_modifier_held(&self) -> bool {
        self.modifier_held(self.config.input.modifier())
    }

    pub fn world_is_modal(&self) -> bool {
        self.modal_window().is_some()
    }

    /// False when the press isn't ours, so the caller forwards it to the client.
    pub fn begin_drag(&mut self, button: u32, cursor: Point<f64, Logical>) -> bool {
        if !self.world_modifier_held() || self.world_is_modal() {
            return false;
        }
        let kind = match button {
            BTN_LEFT => DragKind::Plane,
            BTN_RIGHT => DragKind::Depth,
            _ => return false,
        };
        let Some(hit) = raycast_entity(self, cursor) else { return false };
        self.start_drag(kind, self.window_entity(hit.entity), hit.world_hit, cursor, false)
    }

    /// The client's `xdg_toplevel.move`: it is held by where the cursor's ray passes its middle.
    pub fn begin_client_move(&mut self, entity: Entity, cursor: Point<f64, Logical>) -> bool {
        let Ok(position) = self.world.get::<&Transform>(entity).map(|t| t.translation) else {
            return false;
        };
        let pose = self.wgpu_state.body.pose();
        let depth = (position - pose.position).dot(pose.forward());
        let grabbed_at = pose.position + pose.through(self.ahead_of(cursor)) * depth;
        self.start_drag(DragKind::Plane, entity, grabbed_at, cursor, true)
    }

    fn start_drag(&mut self, kind: DragKind, entity: Entity, grabbed_at: Vector3<f32>, cursor: Point<f64, Logical>, client: bool) -> bool {
        let shrunk = self.unmaximize_for_drag(entity).unwrap_or((1.0, 1.0));
        let Ok((position, rotation)) = self.world.get::<&Transform>(entity).map(|t| (t.translation, t.rotation)) else {
            return false;
        };
        let pose = *self.wgpu_state.body.pose();
        let to_you = pose.axes().transpose();
        let grip = to_you * (position - grabbed_at);
        let layout = self.layout();
        let address = self.villages.address_of(entity);
        let _ = self.world.remove_one::<Velocity>(entity);
        let _ = self.world.remove_one::<Spring>(entity);
        let _ = self.world.remove_one::<Tween>(entity);
        self.drag = Some(Drag {
            kind,
            entity,
            client,
            cursor,
            depth: (-(to_you * (grabbed_at - pose.position)).z).max(NEAREST),
            // The same part of a window that shrank stays under the pointer.
            grip: Vector3::new(grip.x * shrunk.0, grip.y * shrunk.1, grip.z + HOVER_LIFT),
            rotation: Quaternion::from_angle_y(Rad(-pose.heading)) * rotation,
            velocity: Vector3::zero(),
            last_move: Instant::now(),
            lands: None,
            floor: address.map_or(layout.floor_at(position.y), |a| a.floor),
            level: layout.floor_at(pose.position.y),
            carried: false,
            against: [0.0; 2],
        });
        self.hold_window();
        self.focus_entity(entity);
        true
    }

    pub fn update_drag(&mut self, cursor: Point<f64, Logical>) -> bool {
        let to = self.ahead_of(cursor);
        let Some(from) = self.drag.as_ref().map(|d| self.ahead_of(d.cursor)) else {
            return false;
        };
        let pose = *self.wgpu_state.body.pose();
        let Some(drag) = &mut self.drag else { return false };
        let down = (cursor - drag.cursor).y as f32;
        drag.cursor = cursor;
        if drag.kind == DragKind::Depth {
            drag.push(-down * self.config.input.drag_depth_speed);
        } else {
            let now = Instant::now();
            let dt = now.duration_since(drag.last_move).as_secs_f32();
            if dt > 1e-4 {
                drag.velocity = (pose.through(to) - pose.through(from)) * drag.depth / dt;
                drag.last_move = now;
            }
        }
        self.hold_window();
        true
    }

    /// Keeps the window where you hold it, and finds the place it would land on.
    pub(crate) fn hold_window(&mut self) {
        let Some(drag) = &self.drag else { return };
        let (entity, was) = (drag.entity, drag.floor);
        let pose = *self.wgpu_state.body.pose();
        let mut at = pose.position + pose.through(self.ahead_of(drag.cursor)) * drag.depth + pose.axes() * drag.grip;
        let rotation = Quaternion::from_angle_y(Rad(pose.heading)) * drag.rotation;
        let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) else {
            self.drag = None;
            return;
        };
        if let Family::Ground { floor, .. } = self.wgpu_state.family() {
            at.y = at.y.max(floor + FLOOR_GAP + transform.scale.y / 2.0);
        }
        (transform.translation, transform.rotation) = (at, rotation);
        let lands = (!self.is_dialog(entity)).then(|| {
            let layout = self.layout();
            let floor = layout.floor_from(at.y, was);
            let was = self.drag.as_ref().and_then(|d| d.lands.as_ref());
            (floor, self.villages.put_down(entity, layout.on_land(at), floor, pose.heading, was))
        });
        if let Some(drag) = &mut self.drag {
            drag.floor = lands.map_or(was, |(floor, _)| floor);
            drag.lands = lands.map(|(_, to)| to);
        }
    }

    pub(crate) fn holding(&self, entity: Entity) -> bool {
        self.drag.as_ref().is_some_and(|d| d.entity == entity)
    }

    /// A window you can walk with is in your hands.
    pub(crate) fn carrying(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| !self.is_dialog(d.entity)) && !self.world_is_modal()
    }

    pub(crate) fn carried(&mut self) {
        if let Some(drag) = &mut self.drag {
            drag.carried = true;
        }
    }

    /// The ground you stand on: upstairs, while you carry a window there.
    pub(crate) fn standing_family(&self) -> Family {
        let level = self.drag.as_ref().filter(|_| self.carrying()).map_or(0, |d| d.level);
        match self.wgpu_state.family() {
            Family::Ground { floor, eye } => Family::Ground { floor, eye: eye + level as f32 * self.layout().storey },
            Family::Open => Family::Open,
        }
    }

    /// Every frame: a window pushed against a side turns you; held at the top or the bottom, it
    /// takes you up or down a floor.
    pub(crate) fn tick_carrying(&mut self, dt_ms: f32) {
        if !self.carrying() {
            return;
        }
        let dt = dt_ms / 1000.0;
        let Some(at) = self.drag.as_ref().map(|d| d.cursor) else { return };
        let [aside, up] = self.pushing(at);
        let Some(drag) = &mut self.drag else { return };
        drag.against[0] = if aside != 0 { drag.against[0] + dt } else { 0.0 };
        drag.against[1] = if up != 0 { drag.against[1] + dt } else { 0.0 };
        let turn = aside as f32 * TURNS * (drag.against[0] / TURNS_AFTER).min(1.0) * dt;
        let was = drag.level;
        if drag.against[1] >= FLOOR_AFTER {
            drag.against[1] = 0.0;
            drag.level = (was as i8 + up).clamp(0, FLOORS as i8 - 1) as u8;
        }
        let climbed = drag.level as f32 - was as f32;
        if turn != 0.0 {
            self.carried();
            self.look_by(turn, 0.0);
        }
        if climbed != 0.0 {
            self.carried();
            let family = self.standing_family();
            let by = climbed * self.layout().storey;
            self.wgpu_state.body.rise(by, family);
        }
    }

    /// Which sides of all the monitors together the pointer is against: right and up are 1.
    fn pushing(&self, at: Point<f64, Logical>) -> [i8; 2] {
        let Some(here) = self.outputs.at(at).map(|s| s.rect().to_f64()) else { return [0, 0] };
        let beyond = |x: f64, y: f64| !self.outputs.iter().any(|s| s.rect().to_f64().contains((x, y)));
        let (left, top) = (here.loc.x, here.loc.y);
        let (right, bottom) = (left + here.size.w, top + here.size.h);
        let against = |near: bool, x: f64, y: f64| (near && beyond(x, y)) as i8;
        [
            against(at.x >= right - EDGE, right + EDGE, at.y) - against(at.x <= left + EDGE, left - EDGE, at.y),
            against(at.y <= top + EDGE, at.x, top - EDGE) - against(at.y >= bottom - EDGE, at.x, bottom + EDGE),
        ]
    }

    pub fn end_drag(&mut self) -> bool {
        self.hold_window();
        let Some(drag) = self.drag.take() else {
            return false;
        };
        let Ok(at) = self.world.get::<&Transform>(drag.entity).map(|t| t.translation) else {
            return true;
        };
        let Some(lands) = drag.lands else {
            let back = self.wgpu_state.body.pose().axes().z * HOVER_LIFT;
            if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(drag.entity) {
                transform.translation = at - back;
            }
            self.repin_dialog(drag.entity);
            return true;
        };
        let speed = drag.velocity.magnitude();
        let throw = match drag.last_move.elapsed() < AT_REST {
            true => drag.velocity * (MAX_THROW_SPEED / speed.max(MAX_THROW_SPEED)),
            false => Vector3::zero(),
        };
        let thrown = (speed > THROWN && !throw.is_zero()).then(|| self.thrown_to(drag.entity, at, throw)).flatten();
        let home = |villages: &Villages<Entity>| (villages.address_of(drag.entity), villages.stand_of(drag.entity));
        let was = home(&self.villages);
        self.settle_at(drag.entity, thrown.map_or(lands, Destination::Place));
        self.spring_home(drag.entity, throw);

        let id = self.world.get::<&WaylandSurface>(drag.entity).ok().map(|s| s.window_id);
        let left = self.wgpu_state.body.place().window == id && home(&self.villages) != was;
        if thrown.is_none() && (drag.carried || left) {
            self.land_on(drag.entity);
        } else if left {
            self.wgpu_state.body.stay_behind();
        }
        true
    }

    /// Lets go of a window something else needs: it goes back to its place.
    pub(crate) fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            self.go_home(drag.entity, self.config.animation.open_ms);
        }
    }

    /// The next free place the way it was thrown.
    fn thrown_to(&self, entity: Entity, from: Vector3<f32>, throw: Vector3<f32>) -> Option<Address> {
        let size = self.world.get::<&Transform>(entity).map(|t| [t.scale.x, t.scale.y]).ok()?;
        self.layout().nearest_free(&self.villages, from, size, Some(entity), Some(throw))
    }

    fn spring_home(&mut self, entity: Entity, velocity: Vector3<f32>) {
        let Some(home) = self.home(entity).filter(|_| self.config.animation.enabled) else {
            return self.go_home(entity, 0.0);
        };
        let spring = Spring {
            anchor: home.translation,
            facing: Some(home.rotation),
            stiffness: self.config.animation.spring_stiffness,
            damping: self.config.animation.spring_damping,
        };
        let _ = self.world.insert(entity, (Velocity::linear(velocity), spring));
    }

    /// The place the window in your hands would land on, and what tells it from the next one:
    /// the address it would have, if it has one.
    pub(crate) fn landing_spot(&self) -> Option<(Option<Address>, Window)> {
        let drag = self.drag.as_ref()?;
        let (layout, size) = (self.layout(), self.world.get::<&Transform>(drag.entity).map(|t| [t.scale.x, t.scale.y]).ok()?);
        let mut after = self.villages.clone();
        after.settle(drag.entity, drag.lands?);
        let address = after.address_of(drag.entity);
        let mut window = layout.window(&layout.home(&after, drag.entity)?, size, 1.0);
        if address.is_none() {
            // On its own it stands right where you hold it: the light goes behind it, not over it.
            window.centre -= window.normal() * HOVER_LIFT;
        }
        Some((address, window))
    }

    /// What is in your hands and where it would land, for `scene_state`.
    pub(crate) fn drag_report(&self) -> serde_json::Value {
        let Some(drag) = &self.drag else { return serde_json::Value::Null };
        let lands = match drag.lands {
            Some(Destination::Place(address)) => serde_json::json!(address),
            Some(Destination::Together { with, floor, place, .. }) => {
                let with = self.world.get::<&WaylandSurface>(with).ok().map(|s| s.window_id);
                serde_json::json!({ "with": with, "floor": floor, "place": place })
            }
            Some(Destination::Alone(stand)) => serde_json::json!({ "alone": true, "floor": stand.floor }),
            Some(Destination::Village { .. }) | None => serde_json::Value::Null,
        };
        serde_json::json!({
            "window": self.world.get::<&WaylandSurface>(drag.entity).ok().map(|s| s.window_id),
            "lands": lands,
            "floor": drag.level,
        })
    }

    /// Signed wheel notches push a dragged window; false without a drag.
    pub fn wheel_depth(&mut self, steps: f32) -> bool {
        let steps = if self.config.input.invert_scroll { -steps } else { steps };
        let Some(drag) = &self.drag else {
            return false;
        };
        if !drag.client && !self.world_modifier_held() {
            return false;
        }
        if let Some(drag) = &mut self.drag {
            drag.push(steps * self.config.input.drag_depth_speed);
        }
        self.hold_window();
        true
    }

    pub fn move_focused_window(&mut self, direction: Direction) {
        if self.world_is_modal() {
            return;
        }
        let Some(entity) = self.focused_entity() else {
            return;
        };
        self.unmaximize_for_drag(entity);
        let to = self.villages.address_of(entity).and_then(|from| self.villages.step(from, direction));
        let Some(to) = to else {
            return;
        };
        if self.settle_at(entity, Destination::Place(to)) {
            self.go_home(entity, self.config.animation.open_ms);
            self.land_on(entity);
        }
    }
}

#[cfg(test)]
#[path = "../tests/input/drag.rs"]
mod tests;
