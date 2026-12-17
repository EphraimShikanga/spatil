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
