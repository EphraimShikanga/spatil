//! Push/pull detents and the cues that show how deep a dragged window is.

use cgmath::{EuclideanSpace, InnerSpace, Vector3, Vector4};
use hecs::Entity;
use spatil_config::SceneMode;

use super::HOVER_LIFT;
use crate::input::contact::FLOOR_GAP;
use crate::scene::components::{Popup, Transform, WaylandSurface};
use crate::state::SpatilState;

/// Depths closer than this count as the same.
pub const DETENT_EPS: f32 = 1e-4;
/// Windows this far across the view from the dragged one are its neighbours.
pub const NEIGHBOUR_REACH: f32 = 1.5;
/// How much push it takes to leave a detent, in the input's own steps.
pub const WHEEL_HOLD_NOTCHES: f32 = 2.0;
pub const DRAG_HOLD_PX: f32 = 12.0;

/// Moves a depth `from` by `step`, stopping at each of `stops` until `hold` more push has
/// gathered there. `held` is that gathered push while sitting at a stop.
pub fn through_detents(from: f32, step: f32, stops: &[f32], held: &mut Option<f32>, hold: f32) -> f32 {
    let mut at = from;
    let mut rest = step;
    if let Some(gathered) = held.as_mut() {
        *gathered += step;
        if gathered.abs() < hold {
            return at;
        }
        rest = *gathered - hold * gathered.signum();
        *held = None;
    }
    loop {
        if rest == 0.0 {
            return at;
        }
        let ahead = |s: &f32| (s - at) * rest.signum() > DETENT_EPS && (s - at).abs() <= rest.abs();
        let Some(stop) = stops.iter().copied().filter(ahead).min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs())) else {
            return at + rest;
        };
        rest -= stop - at;
        at = stop;
        if rest.abs() < hold {
            *held = Some(rest);
            return at;
        }
        rest -= hold * rest.signum();
    }
}

impl SpatilState {
    /// Pushes the dragged window `amount` toward the eye, through the detents.
    pub(super) fn push_drag_depth(&mut self, amount: f32, hold: f32) {
        let Some(drag) = &self.drag else { return };
        let (entity, normal, last) = (drag.entity, drag.plane_normal, drag.last_position);
        let eye = self.wgpu_state.eye.eye.to_vec();
        let forward = -normal;
        let depth_of = |p: Vector3<f32>| (p - eye).dot(forward);
        // Detents are where the window comes to rest, not where it hovers while held.
        let from = depth_of(last) + HOVER_LIFT;
        let neighbours = self.depth_neighbours(entity, last, forward);
        let mut stops: Vec<f32> = neighbours.iter().map(|&(_, d)| d).collect();
        stops.push(depth_of(self.wgpu_state.eye.target.to_vec()));
        let mut held = drag.held;
        let mut to = through_detents(from, -amount, &stops, &mut held, hold);
        if let Some(lowest) = self.lowest_offset(entity) {
            if self.wgpu_state.scene_mode == SceneMode::Strata && normal.y.abs() > 1e-6 {
                let limit = self.wgpu_state.strata.grid_level + FLOOR_GAP;
                let foot = last.y - lowest;
                let moved = normal.y * (from - to);
                if foot >= limit && foot + moved < limit {
                    to = from - (limit - foot) / normal.y;
                    held = None;
                }
            }
        }
        let target = last + normal * (from - to);
        let aligned = neighbours.iter().find(|&&(_, d)| (d - to).abs() < 2.0 * DETENT_EPS).map(|&(e, _)| e);
        if let Some(drag) = &mut self.drag {
            drag.depth += from - to;
            drag.held = held;
            drag.aligned = aligned;
            drag.last_position = target;
        }
        if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
            transform.translation = target;
        }
    }

    /// The other open windows near `at` across the view, with their view depths.
    fn depth_neighbours(&self, dragged: Entity, at: Vector3<f32>, forward: Vector3<f32>) -> Vec<(Entity, f32)> {
        let eye = self.wgpu_state.eye.eye.to_vec();
        let mut query = self.world.query::<(&Transform, &WaylandSurface)>().without::<&Popup>();
        query
            .iter()
            .filter(|(e, (_, s))| *e != dragged && s.visible && !s.closing)
            .filter_map(|(e, (t, _))| {
                let off = t.translation - at;
                let across = off - forward * off.dot(forward);
                (across.magnitude() < NEIGHBOUR_REACH).then(|| (e, (t.translation - eye).dot(forward)))
            })
            .collect()
    }

    /// How far below its centre a window's lowest point is.
    fn lowest_offset(&self, entity: Entity) -> Option<f32> {
        let transform = self.world.get::<&Transform>(entity).ok()?;
        let m = transform.world_matrix;
        Some(0.5 * (m.x.y.abs() + m.y.y.abs()))
    }

    /// The plumb line under a window dragged in Strata, and the rim of the neighbour it lines
    /// up with: for the renderer, after the world is posed.
    pub fn update_drag_cues(&mut self) {
        let drag = self.drag.as_ref().map(|d| (d.entity, d.aligned));
        let plumb = drag.filter(|_| self.wgpu_state.scene_mode == SceneMode::Strata).and_then(|(entity, _)| {
            let m = self.world.get::<&Transform>(entity).ok()?.world_matrix;
            let mut corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(x, y)| (m * Vector4::new(x, y, 0.0, 1.0)).truncate());
            corners.sort_by(|a, b| a.y.total_cmp(&b.y));
            let edge = (corners[0] + corners[1]) / 2.0;
            (edge.y > self.wgpu_state.strata.grid_level + 1e-3).then_some([edge.x, edge.z, edge.y])
        });
        self.wgpu_state.plumb = plumb;
        self.wgpu_state.rim_surface = drag
            .and_then(|(_, aligned)| aligned)
            .and_then(|e| self.world.get::<&WaylandSurface>(e).ok().map(|s| s.id.clone()));
    }
}

#[cfg(test)]
#[path = "../../tests/input/drag_depth.rs"]
mod tests;
