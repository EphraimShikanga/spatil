use std::time::Instant;

use cgmath::{EuclideanSpace, InnerSpace, Vector3, Zero};
use hecs::Entity;
use smithay::input::keyboard::ModifiersState;
use smithay::utils::{Logical, Point};
use spatil_config::{Direction, Modifier};

use crate::input::raycast::{self, raycast_entity};
use crate::scene::animation::{self, AnimSnapshot, Easing, OnComplete};
use crate::scene::components::{Spring, Transform, Velocity};
use crate::state::SpatilState;

pub const BTN_LEFT: u32 = 0x110;
pub const BTN_RIGHT: u32 = 0x111;
pub const BTN_MIDDLE: u32 = 0x112;

/// How far toward the camera a grabbed window lifts, in world units.
const HOVER_LIFT: f32 = 0.06;

const CENTRE_LIFT: f32 = 0.2;

/// Anything faster is a stalled frame, not intent.
const MAX_THROW_SPEED: f32 = 12.0;

/// Pointer travel (host px) under which a world grab is a click, not a drag.
pub const TAP_SLOP: f64 = 6.0;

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
    grab_offset: Vector3<f32>,
    plane_normal: Vector3<f32>,
    plane_point: Vector3<f32>,
    depth: f32,
    last_position: Vector3<f32>,
    last_cursor: Point<f64, Logical>,
    last_move: Instant,
    velocity: Vector3<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavKind {
    Orbit,
    Pan,
}

pub struct Navigate {
    kind: NavKind,
    last_cursor: Point<f64, Logical>,
    press_cursor: Point<f64, Logical>,
    fly_on_tap: bool,
}

impl Navigate {
    fn new(kind: NavKind, cursor: Point<f64, Logical>, fly_on_tap: bool) -> Self {
        Self { kind, last_cursor: cursor, press_cursor: cursor, fly_on_tap }
    }

    fn was_tap(&self) -> bool {
        let (dx, dy) = (self.last_cursor.x - self.press_cursor.x, self.last_cursor.y - self.press_cursor.y);
        (dx * dx + dy * dy) <= TAP_SLOP * TAP_SLOP
    }
}

fn held(modifier: Modifier, mods: &ModifiersState) -> bool {
    match modifier {
        Modifier::Ctrl => mods.ctrl,
        Modifier::Alt => mods.alt,
        Modifier::Shift => mods.shift,
        Modifier::Logo => mods.logo,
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
        let nav_kind = if self.modifier_held(Modifier::Shift) {
            NavKind::Pan
        } else {
            NavKind::Orbit
        };

        if button == BTN_MIDDLE {
            self.navigate = Some(Navigate::new(nav_kind, cursor, false));
            return true;
        }

        let drag_kind = match button {
            BTN_LEFT => DragKind::Plane,
            BTN_RIGHT => DragKind::Depth,
            _ => return false,
        };

        if let Some(hit) = raycast_entity(self, cursor).map(|hit| (self.window_entity(hit.entity), hit))
            && let Ok(position) = self.world.get::<&Transform>(hit.0).map(|t| t.translation)
        {
            let (target, hit) = hit;
            self.start_drag(drag_kind, target, position, hit.world_hit, false);
            return true;
        }

        if button == BTN_LEFT {
            self.navigate = Some(Navigate::new(nav_kind, cursor, true));
            return true;
        }
        false
    }

    /// The client's `xdg_toplevel.move`: a plane drag grabbed where the cursor ray meets
    /// the drag plane through the window.
    pub fn begin_client_move(&mut self, entity: Entity, cursor: Point<f64, Logical>) -> bool {
        let Ok(position) = self.world.get::<&Transform>(entity).map(|t| t.translation) else {
            return false;
        };
        let plane_normal = -self.wgpu_state.camera.forward();
        let hit = raycast::cursor_ray(self, cursor)
            .and_then(|ray| ray.plane_hit(position, plane_normal))
            .unwrap_or(position);
        self.start_drag(DragKind::Plane, entity, position, hit, true);
        true
    }

    fn start_drag(
        &mut self,
        kind: DragKind,
        target: Entity,
        position: Vector3<f32>,
        grabbed_at: Vector3<f32>,
        client: bool,
    ) {
        let plane_normal = -self.wgpu_state.camera.forward();
        let mut grab_offset = position - grabbed_at;
        if let Some(ratio) = self.unmaximize_for_drag(target) {
            let (right, up) = self.wgpu_state.camera.screen_axes();
            grab_offset = shrink_offset(grab_offset, right, up, ratio);
        }
        self.world.remove_one::<Velocity>(target).ok();
        self.world.remove_one::<Spring>(target).ok();
        self.drag = Some(Drag {
            kind,
            entity: target,
            client,
            grab_offset,
            plane_normal,
            plane_point: position,
            depth: 0.0,
            last_position: position,
            last_cursor: self.pointer_location,
            last_move: Instant::now(),
            velocity: Vector3::zero(),
        });
        self.lift_dragged_window();
        self.focus_entity(target);
    }

    pub fn update_drag(&mut self, cursor: Point<f64, Logical>) -> bool {
        if let Some(nav) = &mut self.navigate {
            let (kind, delta) = (nav.kind, cursor - nav.last_cursor);
            nav.last_cursor = cursor;
            self.navigate_by(kind, delta.x as f32, delta.y as f32);
            return true;
        }

        let Some(drag) = &self.drag else {
            return false;
        };
        if drag.kind == DragKind::Depth {
            let dy = (cursor - drag.last_cursor).y as f32;
            let speed = self.config.input.drag_depth_speed;
            self.push_drag_depth(-dy * speed);
            if let Some(drag) = &mut self.drag {
                drag.last_cursor = cursor;
            }
            return true;
        }

        let (plane_point, plane_normal) = (drag.plane_point, drag.plane_normal);
        let Some(ray) = raycast::cursor_ray(self, cursor) else {
            return true;
        };
        let Some(hit) = ray.plane_hit(plane_point, plane_normal) else {
            return true;
        };

        let (entity, target) = {
            let drag = self.drag.as_mut().expect("checked above");
            let target = hit + drag.grab_offset + drag.plane_normal * (drag.depth + HOVER_LIFT);
            let now = Instant::now();
            let dt = now.duration_since(drag.last_move).as_secs_f32();
            if dt > 1e-4 {
                drag.velocity = (target - drag.last_position) / dt;
                drag.last_move = now;
            }
            drag.last_position = target;
            drag.last_cursor = cursor;
            (drag.entity, target)
        };

        if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
            transform.translation = target;
        }
        true
    }

    pub fn end_drag(&mut self) -> bool {
        if let Some(nav) = self.navigate.take() {
            if nav.fly_on_tap && nav.was_tap() {
                self.fly_to_cursor();
            }
            return true;
        }
        let Some(drag) = self.drag.take() else {
            return false;
        };

        let anchor = drag.last_position - drag.plane_normal * HOVER_LIFT;
        if self.is_dialog(drag.entity) {
            if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(drag.entity) {
                transform.translation = anchor;
            }
            self.repin_dialog(drag.entity);
            return true;
        }
        let speed = drag.velocity.magnitude();
        let throw = if speed > MAX_THROW_SPEED {
            drag.velocity * (MAX_THROW_SPEED / speed)
        } else {
            drag.velocity
        };
        // The axis lock is what stops the spring cancelling the throw
        let _ = self.world.insert(
            drag.entity,
            (
                Velocity::linear(throw),
                Spring {
                    anchor,
                    axis: Some(drag.plane_normal),
                    stiffness: self.config.animation.spring_stiffness,
                    damping: self.config.animation.spring_damping,
                },
            ),
        );
        if !self.config.animation.enabled {
            let _ = self.world.remove_one::<Velocity>(drag.entity);
            let _ = self.world.remove_one::<Spring>(drag.entity);
            if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(drag.entity) {
                transform.translation = anchor;
            }
        }
        self.remember_placement(drag.entity);
        true
    }

    /// Signed wheel notches: depth during a drag, zoom otherwise.
    pub fn wheel_depth_or_zoom(&mut self, steps: f32) -> bool {
        let invert = if self.config.input.invert_scroll_zoom { -1.0 } else { 1.0 };
        let client_move = self.drag.as_ref().is_some_and(|drag| drag.client);
        if !client_move && (!self.world_modifier_held() || self.world_is_modal()) {
            return false;
        }
        if self.drag.is_some() {
            let speed = self.config.input.drag_depth_speed;
            self.push_drag_depth(steps * invert * speed);
        } else {
            self.zoom_at_cursor(steps * invert);
        }
        true
    }

    pub fn zoom_at_cursor(&mut self, steps: f32) {
        let pivot = self.cursor_pivot();
        let speed = self.config.input.zoom_speed;
        self.wgpu_state.camera_controller.zoom_toward(pivot, steps, speed);
    }

    /// Keyboard zoom: no cursor, so it aims straight ahead.
    pub fn zoom_centered(&mut self, steps: f32) {
        let camera = &self.wgpu_state.camera;
        let distance = (camera.eye - camera.target).magnitude();
        let pivot = camera.target.to_vec() + camera.forward() * distance;
        let speed = self.config.input.zoom_speed;
        self.wgpu_state.camera_controller.zoom_toward(pivot, steps, speed);
    }

    fn cursor_pivot(&self) -> Vector3<f32> {
        let camera = &self.wgpu_state.camera;
        let fallback = camera.target.to_vec();
        if let Some(hit) = raycast_entity(self, self.pointer_location) {
            return hit.world_hit;
        }
        self.cursor_on_focal_plane().unwrap_or(fallback)
    }

    pub(crate) fn cursor_on_focal_plane(&self) -> Option<Vector3<f32>> {
        let camera = &self.wgpu_state.camera;
        raycast::cursor_ray(self, self.pointer_location)?
            .plane_hit(camera.target.to_vec(), -camera.forward())
    }

    fn fly_to_cursor(&mut self) {
        let point = self.cursor_pivot();
        self.wgpu_state.camera_controller.look_at(point);
    }

    pub fn centre_spawn_point(&self) -> Vector3<f32> {
        let camera = &self.wgpu_state.camera;
        camera.target.to_vec() - camera.forward() * CENTRE_LIFT
    }

    pub fn cursor_spawn_point(&self) -> Option<Vector3<f32>> {
        self.pointer_moved.then(|| self.cursor_on_focal_plane()).flatten()
    }

    fn push_drag_depth(&mut self, amount: f32) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.depth += amount;
        let target = drag.last_position + drag.plane_normal * amount;
        drag.last_position = target;
        let entity = drag.entity;
        if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
            transform.translation = target;
        }
    }

    fn lift_dragged_window(&mut self) {
        let Some(drag) = &self.drag else {
            return;
        };
        let (entity, lift) = (drag.entity, drag.plane_normal * HOVER_LIFT);
        if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
            transform.translation += lift;
        }
    }

    fn navigate_by(&mut self, kind: NavKind, dx: f32, dy: f32) {
        match kind {
            NavKind::Orbit => {
                // Speeds are radians per pixel; the framing takes degrees.
                let speed = self.config.input.orbit_speed.to_degrees();
                self.wgpu_state.camera_controller.orbit(-dx * speed, dy * speed);
            }
            NavKind::Pan => {
                let speed = self.config.input.pan_speed;
                self.pan_camera(-dx * speed, dy * speed);
            }
        }
    }

    fn pan_camera(&mut self, right_amount: f32, up_amount: f32) {
        let (right, up) = self.wgpu_state.camera.screen_axes();
        let delta = right * right_amount + up * up_amount;
        self.wgpu_state.camera_controller.pan_by(delta);
    }

    pub fn pan_view(&mut self, direction: Direction) {
        let (sx, sy) = direction.screen_step();
        let step = self.config.input.move_step;
        self.pan_camera(sx * step, sy * step);
    }

    pub fn move_focused_window(&mut self, direction: Direction) {
        if self.world_is_modal() {
            return;
        }
        let Some(entity) = self.focused_entity() else {
            return;
        };
        self.unmaximize_for_drag(entity);
        let (right, up) = self.wgpu_state.camera.screen_axes();
        let (sx, sy) = direction.screen_step();
        let step = (right * sx + up * sy) * self.config.input.move_step;

        let Ok(start) = self.world.get::<&Transform>(entity).map(|t| AnimSnapshot::of(&t)) else {
            return;
        };
        let mut end = start;
        end.translation = start.translation + step;

        if self.config.animation.enabled {
            let duration = self.config.animation.open_ms;
            animation::tween_entity(
                &mut self.world,
                entity,
                start,
                end,
                duration,
                Easing::EaseOutCubic,
                OnComplete::Remove,
            );
        } else if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
            end.apply_to(transform);
        }
        self.remember_placement(entity);
    }

    pub(crate) fn remember_placement(&mut self, entity: Entity) {
        let mode = self.config.scene_graph.scene_mode();
        self.remember_placement_in(entity, mode);
    }
}

/// Scales a grab offset in the screen plane, so the same fraction of a window that
/// shrank stays under the pointer.
fn shrink_offset(offset: Vector3<f32>, right: Vector3<f32>, up: Vector3<f32>, ratio: (f32, f32)) -> Vector3<f32> {
    let along = offset.dot(right);
    let rise = offset.dot(up);
    let rest = offset - right * along - up * rise;
    right * along * ratio.0 + up * rise * ratio.1 + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_held_modifier_counts() {
        let mods = ModifiersState { logo: true, ..Default::default() };
        assert!(held(Modifier::Logo, &mods));
        assert!(!held(Modifier::Alt, &mods));
    }

    #[test]
    fn a_shrinking_window_keeps_the_same_fraction_under_the_pointer() {
        let (right, up) = (Vector3::unit_x(), Vector3::unit_y());
        // Grabbed 0.8 left of and 0.4 below the centre of a 1.92 x 1.08 window.
        let offset = Vector3::new(0.8, 0.4, 0.05);
        let shrunk = shrink_offset(offset, right, up, (0.5, 0.25));
        assert!((shrunk - Vector3::new(0.4, 0.1, 0.05)).magnitude() < 1e-6, "{shrunk:?}");
    }

    fn nav(press: (f64, f64), release: (f64, f64)) -> Navigate {
        let mut n = Navigate::new(NavKind::Orbit, press.into(), true);
        n.last_cursor = release.into();
        n
    }

    #[test]
    fn a_still_release_is_a_tap_a_dragged_one_is_not() {
        assert!(nav((100.0, 100.0), (100.0, 100.0)).was_tap());
        // Within the slop: a shaky click still flies.
        assert!(nav((100.0, 100.0), (103.0, 102.0)).was_tap());
        // A real drag past the slop orbits, it does not fly.
        assert!(!nav((100.0, 100.0), (140.0, 100.0)).was_tap());
        assert!(!nav((100.0, 100.0), (100.0, 130.0)).was_tap());
    }
}
