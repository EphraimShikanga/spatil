use super::*;
use cgmath::Zero;

fn camera() -> Camera {
    Camera::new(16.0 / 9.0)
}

#[test]
fn pan_moves_the_eye_and_the_look_at_target_together() {
    let mut c = camera();
    let framing = |target| CameraFraming { distance: 3.0, elevation: 0.0, orbit: 0.0, target, floor: None };

    frame_camera(SceneMode::Strata, &mut c, &framing(Vector3::zero()));
    let (eye, target) = (c.eye, c.target);

    let pan = Vector3::new(1.0, 2.0, 0.0);
    frame_camera(SceneMode::Strata, &mut c, &framing(pan));
    assert_eq!(c.target, target + pan);
    assert_eq!(c.eye, eye + pan);
}

#[test]
fn orbit_swings_the_eye_around_the_target_at_a_fixed_distance() {
    let mut c = camera();
    frame_camera(
        SceneMode::Strata,
        &mut c,
        &CameraFraming { distance: 3.0, elevation: 0.0, orbit: 90.0, target: Vector3::zero(), floor: None },
    );
    // A quarter turn puts the camera on +X, still 3 units out.
    assert!((c.eye.x - 3.0).abs() < 1e-4, "eye.x {}", c.eye.x);
    assert!(c.eye.z.abs() < 1e-4, "eye.z {}", c.eye.z);
    assert!((c.eye.to_vec().magnitude() - 3.0).abs() < 1e-4);
}

#[test]
fn the_straight_on_aether_camera_billboards_to_identity() {
    // The pose Aether panes already hold, so billboarding changes nothing until
    // the view actually orbits.
    let mut c = camera();
    frame_aether(
        &mut c,
        &AetherView {
            distance: 2.5,
            pointer_ndc: [0.0, 0.0],
            parallax_strength: 0.0,
            target: Vector3::zero(),
            orbit: 0.0,
            elevation: 0.0,
        },
    );
    let rotation = billboard_rotation(c.eye, c.target);
    assert!(
        (rotation * Vector3::unit_z() - Vector3::unit_z()).magnitude() < 1e-5,
        "expected identity, got {rotation:?}"
    );
}

#[test]
fn a_billboard_lies_flat_against_the_view_plane_from_any_angle() {
    for (eye, target) in [
        (Point3::new(3.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
        (Point3::new(-2.0, 1.5, -2.0), Point3::new(0.0, 0.0, 0.0)),
        (Point3::new(1.0, 1.0, 1.0), Point3::new(0.5, 0.0, -0.5)),
    ] {
        let rotation = billboard_rotation(eye, target);
        // The quad's local +Z (its face normal) must oppose the view direction.
        let normal = rotation * Vector3::unit_z();
        let back = (eye - target).normalize();
        assert!(
            (normal - back).magnitude() < 1e-4,
            "normal {normal:?} should face the camera along {back:?}"
        );
        // And it must stay upright: no roll about the view axis.
        let up = rotation * Vector3::unit_y();
        assert!(up.y > 0.0, "billboard rolled over: up {up:?}");
    }
}

#[test]
fn a_billboard_degenerates_gracefully_looking_straight_down() {
    let rotation = billboard_rotation(Point3::new(0.0, 5.0, 0.0), Point3::new(0.0, 0.0, 0.0));
    let normal = rotation * Vector3::unit_z();
    assert!((normal - Vector3::unit_y()).magnitude() < 1e-4, "normal {normal:?}");
}

#[test]
fn a_window_opens_facing_the_camera_from_any_angle() {
    let scene = SceneGraph::default();
    for orbit in [0.0, 90.0, 200.0] {
        let mut c = camera();
        frame_camera(
            SceneMode::Strata,
            &mut c,
            &CameraFraming { distance: 3.0, elevation: 0.0, orbit, target: Vector3::zero(), floor: None },
        );
        let facing = billboard_rotation(c.eye, c.target);
        let t = default_transform(SceneMode::Strata, 1, &scene, facing);

        // It reclines by window_pitch, so the angle to the view direction is
        // that pitch whatever the orbit -- never facing away.
        let normal = t.rotation * Vector3::unit_z();
        let to_camera = (c.eye - c.target).normalize();
        let angle = normal.dot(to_camera).clamp(-1.0, 1.0).acos().to_degrees();
        assert!(
            (angle - scene.strata.window_pitch).abs() < 0.1,
            "orbit {orbit}: window is {angle} deg off the camera, expected ~{}",
            scene.strata.window_pitch
        );
    }
}

#[test]
fn the_unorbited_camera_reproduces_the_original_spawn_pose() {
    // Navigation must not have moved the furniture: with the default view,
    // `facing` is identity and the pose is the pre-phase-3 one exactly.
    let scene = SceneGraph::default();
    let t = default_transform(SceneMode::Strata, 1, &scene, Quaternion::one());
    let expected = Quaternion::from_angle_x(Deg(-scene.strata.window_pitch));
    assert!((t.rotation - expected).magnitude() < 1e-6, "got {:?}", t.rotation);

    let t = default_transform(SceneMode::Aether, 1, &scene, Quaternion::one());
    assert!((t.rotation - Quaternion::one()).magnitude() < 1e-6);
}

#[test]
fn fit_distance_frames_the_requested_fraction_of_the_view() {
    let (fovy, height) = (45.0, 1.08);
    let d = fit_distance(fovy, height, 1.0);
    // At d the viewport is exactly as tall as the quad.
    let viewport = 2.0 * d * (fovy * 0.5f32).to_radians().tan();
    assert!((viewport - height).abs() < 1e-4, "viewport {viewport} vs height {height}");

    // Half the fill needs twice the distance.
    assert!((fit_distance(fovy, height, 0.5) - 2.0 * d).abs() < 1e-4);
}

#[test]
fn the_strata_eye_never_goes_under_the_floor() {
    let mut c = camera();
    let floor = -0.6 + 0.15;
    for elevation in [-85.0, -40.0, -10.0, 0.0] {
        let framing = CameraFraming { distance: 3.0, elevation, orbit: 30.0, target: Vector3::zero(), floor: Some(floor) };
        frame_camera(SceneMode::Strata, &mut c, &framing);
        assert!(c.eye.y >= floor - 1e-4, "elevation {elevation}: eye at {}", c.eye.y);
    }
    // Above the floor, the elevation is as asked.
    let framing = CameraFraming { distance: 3.0, elevation: 20.0, orbit: 0.0, target: Vector3::zero(), floor: Some(floor) };
    frame_camera(SceneMode::Strata, &mut c, &framing);
    assert!((c.eye.y - 3.0 * 20f32.to_radians().sin()).abs() < 1e-4);
    assert!((min_elevation(0.0, 3.0, -0.45) - (-0.15f32).asin().to_degrees()).abs() < 1e-4);
}
