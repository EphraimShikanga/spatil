use super::*;
use cgmath::InnerSpace;

fn physics() -> Physics {
    Physics { damping: 0.02, spring_stiffness: 220.0, spring_damping: 22.0 }
}

fn settle(c: &mut CameraController) {
    for _ in 0..600 {
        c.tick(16.0, physics());
    }
}

#[test]
fn smoothing_converges_on_the_requested_view() {
    let mut c = CameraController::default();
    c.orbit(30.0, 10.0);
    c.pan_by(Vector3::new(0.5, 0.0, 0.0));
    // The request is instant; the view it frames with has to catch up.
    assert_eq!(c.smoothed().0, 0.0);

    settle(&mut c);
    let (yaw, pitch, pan, zoom) = c.smoothed();
    assert!((yaw - 30.0).abs() < 0.01, "yaw {yaw}");
    assert!((pitch - 10.0).abs() < 0.01, "pitch {pitch}");
    assert!((pan.x - 0.5).abs() < 0.01, "pan.x {}", pan.x);
    assert!((zoom - 1.0).abs() < 0.01, "zoom {zoom}");
}

fn zoom_centered(c: &mut CameraController, steps: f32) {
    let pivot = c.pan;
    c.zoom_toward(pivot, steps, 0.1);
}

#[test]
fn zoom_is_geometric_within_range_and_clamps() {
    let mut c = CameraController::default();
    zoom_centered(&mut c, 1.0);
    assert!((c.zoom - 0.9).abs() < 1e-5, "one notch in: {}", c.zoom);
    zoom_centered(&mut c, -1.0);
    assert!((c.zoom - 1.0).abs() < 1e-5, "back out: {}", c.zoom);

    for _ in 0..500 {
        zoom_centered(&mut c, 1.0);
    }
    assert_eq!(c.zoom, ZOOM_MIN);
    for _ in 0..1000 {
        zoom_centered(&mut c, -1.0);
    }
    assert_eq!(c.zoom, ZOOM_MAX);
}

#[test]
fn walking_in_reaches_a_pivot_deep_in_the_scene() {
    // A deep window used to be unreachable (asymptotic travel); a walk arrives.
    let mut c = CameraController::default();
    let deep = Vector3::new(0.0, 0.0, -12.0);
    for _ in 0..120 {
        c.zoom_toward(deep, 1.0, 0.1);
    }
    assert!(
        (c.pan - deep).magnitude() < 0.2,
        "should reach the deep pivot, stopped at {:?}",
        c.pan
    );
}

/// Where the eye ends up for a given controller state, mirroring how
/// `scene::mode::frame_camera` builds it: target + direction × distance × zoom.
fn eye(c: &CameraController, base_distance: f32, direction: Vector3<f32>) -> Vector3<f32> {
    c.pan + direction * (base_distance * c.zoom)
}

#[test]
fn zooming_toward_a_pivot_keeps_that_pivot_fixed_on_screen() {
    let direction = Vector3::new(0.0, 0.0, 1.0);
    let base = 3.0;
    let pivot = Vector3::new(1.0, 0.5, 0.0);

    let mut c = CameraController::default();
    let before = eye(&c, base, direction);

    c.zoom_toward(pivot, 1.0, 0.1);
    let after = eye(&c, base, direction);

    // The defining property: eye_new == pivot + (eye_old - pivot) * factor.
    let factor = c.zoom;
    let expected = pivot + (before - pivot) * factor;
    assert!(
        (after - expected).magnitude() < 1e-5,
        "eye {after:?} should scale about the pivot to {expected:?}"
    );
    // And it actually travelled toward the pivot rather than straight in.
    assert!(c.pan.x > 0.0 && c.pan.y > 0.0, "pan should chase the pivot, got {:?}", c.pan);
}

#[test]
fn zooming_toward_a_pivot_converges_on_it() {
    let mut c = CameraController::default();
    let pivot = Vector3::new(2.0, 0.0, -1.0);
    for _ in 0..200 {
        c.zoom_toward(pivot, 1.0, 0.1);
    }
    assert_eq!(c.zoom, ZOOM_MIN, "zoom should bottom out, then walk");
    assert!(
        (c.pan - pivot).magnitude() < 0.05,
        "scrolling in at a point should arrive at it, stopped at {:?}",
        c.pan
    );
}

#[test]
fn scrolling_out_from_a_flown_to_point_keeps_looking_at_it() {
    let mut c = CameraController::default();
    let pivot = Vector3::new(2.0, 0.0, -1.0);
    for _ in 0..200 {
        c.zoom_toward(pivot, 1.0, 0.1);
    }
    // Having arrived, backing off must pull the distance out again without
    // abandoning the thing you flew to.
    for _ in 0..20 {
        c.zoom_toward(pivot, -1.0, 0.1);
    }
    assert!(c.zoom > 0.9, "distance should recover, zoom {}", c.zoom);
    assert!(
        (c.pan - pivot).magnitude() < 0.05,
        "backing off should keep the pivot framed, looking at {:?}",
        c.pan
    );
}

#[test]
fn zooming_out_pins_at_the_far_clamp_without_running_away() {
    let mut c = CameraController::default();
    let pivot = Vector3::new(5.0, 0.0, 0.0);
    for _ in 0..200 {
        c.zoom_toward(pivot, -1.0, 0.1);
    }
    assert_eq!(c.zoom, ZOOM_MAX);
    // Past the far clamp we pin instead of dollying, so the camera parks rather
    // than being flung into the void.
    assert!(
        c.pan.magnitude() < 100.0,
        "camera ran away to {:?} on repeated zoom-out",
        c.pan
    );
}

#[test]
fn keyboard_zoom_about_the_look_at_does_not_pan_within_range() {
    let mut c = CameraController::default();
    c.pan_by(Vector3::new(1.0, 2.0, 3.0));
    let before = c.pan;
    zoom_centered(&mut c, 1.0);
    assert!((c.pan - before).magnitude() < 1e-6, "keyboard zoom must not pan");
    assert!((c.zoom - 0.9).abs() < 1e-5);
}

#[test]
fn look_at_sends_the_camera_to_a_coordinate() {
    let mut c = CameraController::default();
    c.orbit(30.0, 10.0);
    c.look_at(Vector3::new(4.0, -1.0, 2.0));
    settle(&mut c);
    let (yaw, _, pan, _) = c.smoothed();
    assert!((pan - Vector3::new(4.0, -1.0, 2.0)).magnitude() < 0.01, "pan {pan:?}");
    // Going somewhere must not silently re-aim the camera.
    assert!((yaw - 30.0).abs() < 0.01, "look_at should keep the angles, yaw {yaw}");
}

#[test]
fn a_glide_decays_with_damping_and_stops() {
    let v = Vector3::new(1.0, 0.0, 0.0);
    let (moved, left) = glide_step(v, 0.5, 0.04);
    assert!((moved.x - 0.5).abs() < 1e-6);
    assert!((left.x - 0.2).abs() < 1e-5, "0.04^0.5 of the speed survives half a second: {left:?}");

    let mut c = CameraController::default();
    c.glide(v);
    settle(&mut c);
    assert!(!c.gliding(), "a glide comes to rest");
    assert!(c.pan.x > 0.2, "and travelled: {:?}", c.pan);
}

#[test]
fn aiming_the_camera_stops_a_glide() {
    let mut c = CameraController::default();
    c.glide(Vector3::new(1.0, 0.0, 0.0));
    c.look_at(Vector3::new(0.0, 1.0, 0.0));
    assert!(!c.gliding());
    c.glide(Vector3::new(1.0, 0.0, 0.0));
    c.reset();
    assert!(!c.gliding());
}

#[test]
fn pitch_is_clamped_short_of_the_poles() {
    let mut c = CameraController::default();
    c.orbit(0.0, 1000.0);
    assert_eq!(c.orbit_pitch, PITCH_LIMIT);
    c.orbit(0.0, -10_000.0);
    assert_eq!(c.orbit_pitch, -PITCH_LIMIT);
}

#[test]
fn reset_eases_back_to_the_configured_framing() {
    let mut c = CameraController::default();
    c.orbit(45.0, 20.0);
    zoom_centered(&mut c, 3.0);
    settle(&mut c);

    c.reset();
    settle(&mut c);
    let (yaw, pitch, pan, zoom) = c.smoothed();
    assert!(yaw.abs() < 0.01 && pitch.abs() < 0.01);
    assert!(pan.magnitude() < 0.01);
    assert!((zoom - 1.0).abs() < 0.01);
}

#[test]
fn a_pitch_floor_stops_the_orbit_and_doesnt_wind_up() {
    let mut c = CameraController::default();
    c.hold_pitch_above(-10.0);
    c.orbit(0.0, -50.0);
    assert_eq!(c.orbit_pitch, -10.0);
    // Turning back up starts moving at once: nothing was stored past the floor.
    c.orbit(0.0, 5.0);
    assert_eq!(c.orbit_pitch, -5.0);
}

/// Where `p` sits in the camera's own frame (right, up, forward), for a Strata framing.
fn in_view(c: &CameraController, base_orbit: f32, base_elev: f32, p: Vector3<f32>) -> Vector3<f32> {
    use crate::renderer::pipeline::Camera;
    use crate::scene::mode::{CameraFraming, frame_camera};
    use cgmath::EuclideanSpace;
    let mut camera = Camera::new(16.0 / 9.0);
    let framing = CameraFraming { distance: 3.0, elevation: base_elev + c.orbit_pitch, orbit: base_orbit + c.orbit_yaw, target: c.pan, floor: None };
    frame_camera(spatil_config::SceneMode::Strata, &mut camera, &framing);
    let (right, up) = camera.screen_axes();
    let off = p - camera.eye.to_vec();
    Vector3::new(off.dot(right), off.dot(up), off.dot(camera.forward()))
}

#[test]
fn an_orbit_about_a_point_keeps_that_point_where_it_is_on_screen() {
    let pivot = Vector3::new(0.8, -0.6, 1.1);
    for (yaw, pitch) in [(25.0, 0.0), (0.0, 12.0), (-40.0, -8.0), (70.0, 20.0)] {
        let mut c = CameraController::default();
        let before = in_view(&c, 10.0, 15.0, pivot);
        c.orbit_about(pivot, yaw, pitch, 10.0);
        let after = in_view(&c, 10.0, 15.0, pivot);
        assert!((before - after).magnitude() < 1e-4, "yaw {yaw} pitch {pitch}: {before:?} → {after:?}");
        assert!((c.orbit_yaw - yaw).abs() < 1e-6 && (c.orbit_pitch - pitch).abs() < 1e-6);
    }
}

#[test]
fn an_orbit_about_the_look_at_is_a_plain_orbit() {
    let mut about = CameraController::default();
    let mut plain = CameraController::default();
    about.orbit_about(Vector3::zero(), 30.0, 10.0, 0.0);
    plain.orbit(30.0, 10.0);
    assert!((about.pan - plain.pan).magnitude() < 1e-6);
}

#[test]
fn a_clamped_pitch_only_turns_as_far_as_it_went() {
    let pivot = Vector3::new(0.5, 0.0, 0.5);
    let mut c = CameraController::default();
    c.orbit_about(pivot, 0.0, 80.0, 0.0);
    let before = in_view(&c, 0.0, 0.0, pivot);
    c.orbit_about(pivot, 0.0, 30.0, 0.0);
    let after = in_view(&c, 0.0, 0.0, pivot);
    assert!((before - after).magnitude() < 1e-4, "{before:?} → {after:?}");
}
