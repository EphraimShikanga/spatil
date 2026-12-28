use cgmath::{InnerSpace, Matrix4, SquareMatrix, Vector3, Vector4};
use hecs::Entity;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};

use crate::renderer::SurfaceQuad;
use crate::scene::components::{Transform, WaylandSurface};
use crate::state::SpatilState;

#[derive(Debug, Clone, Copy)]
pub struct Ray {
    pub origin: Vector3<f32>,
    pub direction: Vector3<f32>,
}

impl Ray {
    pub fn plane_hit(&self, point: Vector3<f32>, normal: Vector3<f32>) -> Option<Vector3<f32>> {
        let denominator = self.direction.dot(normal);
        if denominator.abs() < 1e-6 {
            return None;
        }
        let t = (point - self.origin).dot(normal) / denominator;
        (t > 0.0).then(|| self.origin + self.direction * t)
    }
}

pub struct SurfaceHit {
    pub entity: Entity,
    pub surface: WlSurface,
    pub world_hit: Vector3<f32>,
    pub local_point: Point<f64, Logical>,
}

/// `cursor_pos` is in the global layout space; the output under it casts the ray.
pub fn cursor_ray(state: &SpatilState, cursor_pos: Point<f64, Logical>) -> Option<Ray> {
    let slot = state.outputs.at(cursor_pos)?;
    let (width, height) = (slot.size().0 as f32, slot.size().1 as f32);
    let local = slot.local(cursor_pos);

    // Logical cursor -> NDC. Screen Y grows downward, clip Y upward, so flip Y.
    let ndc_x = (local.x as f32 / width) * 2.0 - 1.0;
    let ndc_y = 1.0 - (local.y as f32 / height) * 2.0;

    let inv_vp = slot.camera.build_inverse_view_projection_matrix()?;

    // Unproject the near (z=0) and far (z=1) clip points.
    let near = unproject(&inv_vp, ndc_x, ndc_y, 0.0)?;
    let far = unproject(&inv_vp, ndc_x, ndc_y, 1.0)?;
    Some(Ray { origin: near, direction: (far - near).normalize() })
}

/// Where `ray` meets the plane of a quad placed by `world_matrix`, as a surface-local point
/// on a `size` surface (y down), with the world point and whether it lies on the quad.
/// Points past the quad's edges continue its plane.
pub fn plane_point(
    world_matrix: &Matrix4<f32>,
    ray: &Ray,
    size: (u32, u32),
) -> Option<(Point<f64, Logical>, Vector3<f32>, bool)> {
    let inv_model = world_matrix.invert()?;
    let local_origin = (inv_model * ray.origin.extend(1.0)).truncate();
    let local_dir = (inv_model * ray.direction.extend(0.0)).truncate();
    if local_dir.z.abs() < 1e-6 {
        return None;
    }
    let t = -local_origin.z / local_dir.z;
    if t <= 0.0 {
        return None;
    }
    let hit = local_origin + local_dir * t;
    let inside = (-0.5..=0.5).contains(&hit.x) && (-0.5..=0.5).contains(&hit.y);
    let world_hit = (world_matrix * hit.extend(1.0)).truncate();
    // Local [-0.5, 0.5] -> UV -> surface-local coordinates, v flips.
    let u = (hit.x + 0.5) as f64;
    let v = (0.5 - hit.y) as f64;
    let local = Point::<f64, Logical>::from((u * size.0 as f64, v * size.1 as f64));
    Some((local, world_hit, inside))
}

/// The surface's size, not its texture's: a viewport may scale one to the other.
pub(crate) fn surface_size(state: &SpatilState, surface: &WaylandSurface) -> Option<(u32, u32)> {
    let (_, SurfaceQuad { quad, .. }) = state.wgpu_state.quads.iter().find(|(id, _)| *id == surface.id)?;
    Some(match surface.size {
        (0, _) | (_, 0) => (quad.width, quad.height),
        size => size,
    })
}

pub fn raycast_entity(state: &SpatilState, cursor_pos: Point<f64, Logical>) -> Option<SurfaceHit> {
    let ray = cursor_ray(state, cursor_pos)?;
    let mut best: Option<((u8, f32), SurfaceHit)> = None;
    let output = state.glass_at(cursor_pos);
    let world_shows = state.fullscreen_on(&output).is_none() && !state.in_the_gap(cursor_pos);

    for (entity, (transform, surface)) in state.world.query::<(&Transform, &WaylandSurface)>().iter()
    {
        if !surface.visible || surface.closing {
            continue;
        }
        let over = state.over_the_world(state.window_entity(entity), &output);
        if over.is_none() || over == Some(0) && !world_shows {
            continue;
        }
        let Some(size) = surface_size(state, surface) else {
            continue;
        };
        let Some((local_point, world_hit, true)) = plane_point(&transform.world_matrix, &ray, size) else {
            continue;
        };
        if !state.in_the_way(entity, cursor_pos) {
            continue;
        }
        // Front-most window wins.
        let distance = (u8::MAX - over.unwrap_or(0), (world_hit - ray.origin).magnitude());
        if best.as_ref().is_some_and(|(d, _)| *d <= distance) {
            continue;
        }
        best = Some((
            distance,
            SurfaceHit { entity, surface: surface.surface.clone(), world_hit, local_point },
        ));
    }

    best.map(|(_, hit)| hit)
}

/// The surface-local point under `cursor_pos` on `entity`'s plane, also past its edges.
pub fn surface_point(state: &SpatilState, entity: Entity, cursor_pos: Point<f64, Logical>) -> Option<Point<f64, Logical>> {
    let ray = cursor_ray(state, cursor_pos)?;
    let mut query = state.world.query_one::<(&Transform, &WaylandSurface)>(entity).ok()?;
    let (transform, surface) = query.get()?;
    let size = surface_size(state, surface)?;
    plane_point(&transform.world_matrix, &ray, size).map(|(local, _, _)| local)
}

/// The app surface that hears the pointer at `cursor_pos`. The back of a window hears nothing.
pub fn raycast_surface(
    state: &SpatilState,
    cursor_pos: Point<f64, Logical>,
) -> Option<(WlSurface, Point<f64, Logical>)> {
    raycast_entity(state, cursor_pos)
        .filter(|hit| !state.shows_its_back(hit.entity, cursor_pos))
        .map(|hit| (hit.surface, hit.local_point))
}

fn unproject(inv_vp: &Matrix4<f32>, x: f32, y: f32, z: f32) -> Option<Vector3<f32>> {
    let p = inv_vp * Vector4::new(x, y, z, 1.0);
    if p.w.abs() < 1e-6 {
        return None;
    }
    Some(p.truncate() / p.w)
}

#[cfg(test)]
#[path = "../tests/input/raycast.rs"]
mod tests;
