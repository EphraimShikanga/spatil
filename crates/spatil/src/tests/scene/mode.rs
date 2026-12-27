use super::*;
use cgmath::{InnerSpace, One, Zero};
use spatil_world::camera::Camera;
use spatil_world::mode::{CameraFraming, billboard_rotation, frame_camera};

fn camera() -> Camera {
    Camera::new(16.0 / 9.0)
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
