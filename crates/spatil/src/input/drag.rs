use std::time::Instant;

use cgmath::{EuclideanSpace, InnerSpace, Vector3, Zero};
use hecs::Entity;
use smithay::input::keyboard::ModifiersState;
use smithay::utils::{Logical, Point};
use spatil_config::{Direction, Modifier, SceneMode};
use spatil_world::animation::Easing;
use spatil_world::body::FLOOR_GAP;

use crate::input::raycast::{self, raycast_entity};
use crate::scene::animation::{self, AnimSnapshot, OnComplete};
use crate::scene::components::{Spring, Transform, Velocity};
use crate::state::SpatilState;

pub const BTN_LEFT: u32 = 0x110;
pub const BTN_RIGHT: u32 = 0x111;
pub const BTN_MIDDLE: u32 = 0x112;

/// How far toward you a grabbed window lifts, in world units.
const HOVER_LIFT: f32 = 0.06;

const CENTRE_LIFT: f32 = 0.2;

/// Anything faster is a stalled frame, not intent.
const MAX_THROW_SPEED: f32 = 12.0;

/// Pointer travel (host px) under which a press is still a tap.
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

pub(crate) fn held(modifier: Modifier, mods: &ModifiersState) -> bool {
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
        false
    }

    /// The client's `xdg_toplevel.move`: a plane drag grabbed where the cursor ray meets
    /// the drag plane through the window.
    pub fn begin_client_move(&mut self, entity: Entity, cursor: Point<f64, Logical>) -> bool {
        let Ok(position) = self.world.get::<&Transform>(entity).map(|t| t.translation) else {
            return false;
        };
        let plane_normal = -self.wgpu_state.eye.forward();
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
        let plane_normal = -self.wgpu_state.eye.forward();
        let mut grab_offset = position - grabbed_at;
        if let Some(ratio) = self.unmaximize_for_drag(target) {
            let (right, up) = self.wgpu_state.eye.screen_axes();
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
            last_position: position + plane_normal * HOVER_LIFT,
            last_cursor: self.pointer_location,
            last_move: Instant::now(),
            velocity: Vector3::zero(),
        });
        self.lift_dragged_window();
        self.focus_entity(target);
    }

    pub fn update_drag(&mut self, cursor: Point<f64, Logical>) -> bool {
        let Some(drag) = &self.drag else {
            return false;
        };
        if drag.kind == DragKind::Depth {
            let dy = (cursor - drag.last_cursor).y as f32;
            self.push_drag_depth(-dy * self.config.input.drag_depth_speed);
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

    /// Signed wheel notches push a dragged window; false without a drag.
    pub fn wheel_depth(&mut self, steps: f32) -> bool {
        let steps = if self.config.input.invert_scroll { -steps } else { steps };
        let Some(drag) = &self.drag else {
            return false;
        };
        if !drag.client && !self.world_modifier_held() {
            return false;
        }
        self.push_drag_depth(steps * self.config.input.drag_depth_speed);
        true
    }

    /// Moves the dragged window `amount` toward the eye; it stops on the Strata floor.
    fn push_drag_depth(&mut self, amount: f32) {
        let Some(drag) = &self.drag else {
            return;
        };
        let (entity, normal, last) = (drag.entity, drag.plane_normal, drag.last_position);
        let mut toward = amount;
        if self.wgpu_state.scene_mode == SceneMode::Strata
            && let Some(lowest) = self.lowest_offset(entity)
        {
            let limit = self.wgpu_state.strata.grid_level + FLOOR_GAP;
            let foot = last.y - lowest;
            if foot >= limit && foot + normal.y * toward < limit {
                toward = (limit - foot) / normal.y;
            }
        }
        let target = last + normal * toward;
        if let Some(drag) = &mut self.drag {
            drag.depth += toward;
            drag.last_position = target;
        }
        if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
            transform.translation = target;
        }
    }

    /// How far below its centre a window's lowest point is.
    fn lowest_offset(&self, entity: Entity) -> Option<f32> {
        let m = self.world.get::<&Transform>(entity).ok()?.world_matrix;
        Some(0.5 * (m.x.y.abs() + m.y.y.abs()))
    }

    pub fn centre_spawn_point(&self) -> Vector3<f32> {
        let camera = &self.wgpu_state.eye;
        camera.target.to_vec() - camera.forward() * CENTRE_LIFT
    }

    /// Until the pointer has moved, new windows stand in rows in front of you.
    pub fn row_spawn_point(&self, count: usize) -> Vector3<f32> {
        const COLUMNS: usize = 3;
        let (right, _) = self.wgpu_state.eye.screen_axes();
        let forward = self.wgpu_state.eye.forward();
        let column = (count % COLUMNS) as f32 - (COLUMNS as f32 - 1.0) / 2.0;
        self.centre_spawn_point() + right * column * 0.9 + forward * (count / COLUMNS) as f32 * 0.6
    }

    pub fn cursor_spawn_point(&self) -> Option<(Vector3<f32>, Option<crate::input::contact::StandsOn>)> {
        self.pointer_moved.then(|| self.contact_spawn_point()).flatten()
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

    pub fn move_focused_window(&mut self, direction: Direction) {
        if self.world_is_modal() {
            return;
        }
        let Some(entity) = self.focused_entity() else {
            return;
        };
        self.unmaximize_for_drag(entity);
        let (right, up) = self.wgpu_state.eye.screen_axes();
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
#[path = "../tests/input/drag.rs"]
mod tests;
