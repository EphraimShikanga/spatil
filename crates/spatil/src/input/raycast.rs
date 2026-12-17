use cgmath::{InnerSpace, Matrix4, SquareMatrix, Vector3, Vector4};
use hecs::Entity;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};

use crate::renderer::SurfaceQuad;
use crate::scene::components::{Transform, WaylandSurface};
use crate::state::SpatilState;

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

/// `cursor_pos` is in host-window pixels.
pub fn cursor_ray(state: &SpatilState, cursor_pos: Point<f64, Logical>) -> Option<Ray> {
    let width = state.wgpu_state.width as f32;
    let height = state.wgpu_state.height as f32;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }

    // Cursor pixels -> NDC. Screen Y grows downward, clip Y upward, so flip Y.
    let ndc_x = (cursor_pos.x as f32 / width) * 2.0 - 1.0;
    let ndc_y = 1.0 - (cursor_pos.y as f32 / height) * 2.0;

    let inv_vp = state.wgpu_state.camera.build_inverse_view_projection_matrix()?;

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
fn surface_size(state: &SpatilState, surface: &WaylandSurface) -> Option<(u32, u32)> {
    let (_, SurfaceQuad { quad, .. }) = state.wgpu_state.quads.iter().find(|(id, _)| *id == surface.id)?;
    Some(match surface.size {
        (0, _) | (_, 0) => (quad.width, quad.height),
        size => size,
    })
}

pub fn raycast_entity(state: &SpatilState, cursor_pos: Point<f64, Logical>) -> Option<SurfaceHit> {
    let ray = cursor_ray(state, cursor_pos)?;
    let mut best: Option<(f32, SurfaceHit)> = None;

    for (entity, (transform, surface)) in state.world.query::<(&Transform, &WaylandSurface)>().iter()
    {
        if !surface.visible || surface.closing {
            continue;
        }
        let Some(size) = surface_size(state, surface) else {
            continue;
        };
        let Some((local_point, world_hit, true)) = plane_point(&transform.world_matrix, &ray, size) else {
            continue;
        };
        // Front-most window wins.
        let distance = (world_hit - ray.origin).magnitude();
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

pub fn raycast_surface(
    state: &SpatilState,
    cursor_pos: Point<f64, Logical>,
) -> Option<(WlSurface, Point<f64, Logical>)> {
    raycast_entity(state, cursor_pos).map(|hit| (hit.surface, hit.local_point))
}

fn unproject(inv_vp: &Matrix4<f32>, x: f32, y: f32, z: f32) -> Option<Vector3<f32>> {
    let p = inv_vp * Vector4::new(x, y, z, 1.0);
    if p.w.abs() < 1e-6 {
        return None;
    }
    Some(p.truncate() / p.w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ray_meets_a_screen_parallel_plane_where_it_should() {
        // Looking down -Z at a plane 2 units out, normal facing the camera.
        let ray = Ray { origin: Vector3::new(0.0, 0.0, 5.0), direction: -Vector3::unit_z() };
        let hit = ray
            .plane_hit(Vector3::new(0.0, 0.0, 3.0), Vector3::unit_z())
            .expect("a head-on ray must hit");
        assert!((hit - Vector3::new(0.0, 0.0, 3.0)).magnitude() < 1e-5, "{hit:?}");
    }

    #[test]
    fn an_off_axis_ray_lands_on_the_plane_not_the_plane_point() {
        let ray = Ray {
            origin: Vector3::new(0.0, 0.0, 5.0),
            direction: Vector3::new(1.0, 1.0, -2.0).normalize(),
        };
        let hit = ray
            .plane_hit(Vector3::new(0.0, 0.0, 3.0), Vector3::unit_z())
            .expect("hit expected");
        // Two units of travel in Z means one unit each in X and Y.
        assert!((hit.z - 3.0).abs() < 1e-5, "z {}", hit.z);
        assert!((hit.x - 1.0).abs() < 1e-5, "x {}", hit.x);
        assert!((hit.y - 1.0).abs() < 1e-5, "y {}", hit.y);
    }

    #[test]
    fn a_parallel_or_behind_ray_misses() {
        // Parallel to the plane: no intersection at all.
        let parallel = Ray { origin: Vector3::new(0.0, 0.0, 5.0), direction: Vector3::unit_x() };
        assert!(parallel.plane_hit(Vector3::new(0.0, 0.0, 3.0), Vector3::unit_z()).is_none());

        // Plane behind the camera: rejected rather than reported at negative t.
        let behind = Ray { origin: Vector3::new(0.0, 0.0, 5.0), direction: -Vector3::unit_z() };
        assert!(behind.plane_hit(Vector3::new(0.0, 0.0, 9.0), Vector3::unit_z()).is_none());
    }

    /// A touch on a window orbited away from the camera keeps landing on the window's own
    /// plane, also past its edge, where the A3 resize maths puts that pixel.
    #[test]
    fn a_tilted_window_maps_points_on_its_plane_like_the_resize_maths() {
        use crate::input::resize::WindowPlane;
        use cgmath::{Deg, Quaternion, Rotation3};

        let centre = Vector3::new(0.3, -0.2, -2.0);
        let rotation = Quaternion::from_angle_y(Deg(55.0)) * Quaternion::from_angle_x(Deg(-20.0));
        let (w, h) = (800u32, 600u32);
        let scale = (1.6f32, 1.2f32);
        let world_matrix = Matrix4::from_translation(centre)
            * Matrix4::from(rotation)
            * Matrix4::from_nonuniform_scale(scale.0, scale.1, 1.0);
        let plane = WindowPlane { rotation, units_per_px: (scale.0 / w as f32, scale.1 / h as f32) };
        let eye = Vector3::new(-0.4, 0.5, 1.0);

        for (px, on_quad) in [((400.0, 300.0), true), ((120.0, 510.0), true), ((1150.0, -80.0), false)] {
            let world = plane.point(centre, (w as f32, h as f32), px);
            let ray = Ray { origin: eye, direction: (world - eye).normalize() };
            let (local, hit, inside) = plane_point(&world_matrix, &ray, (w, h)).expect("the plane faces the eye");
            assert!((local.x - px.0 as f64).abs() < 1e-2 && (local.y - px.1 as f64).abs() < 1e-2, "{px:?} -> {local:?}");
            assert!((hit - world).magnitude() < 1e-4);
            assert_eq!(inside, on_quad, "{px:?}");
        }

        let along = rotation * Vector3::unit_x();
        let parallel = Ray { origin: centre + rotation * Vector3::unit_z(), direction: along };
        assert!(plane_point(&world_matrix, &parallel, (w, h)).is_none());
    }
}
