use super::*;
use crate::scene::camera_controller::CameraController;
use GestureKind::*;

fn free(fingers: u32) -> RouteInput {
    RouteInput { fingers, enabled: true, ..Default::default() }
}

#[test]
fn the_world_gestures_on_open_ground() {
    assert_eq!(route(Swipe, &free(3)), Route::Pan);
    assert_eq!(route(Swipe, &free(4)), Route::FourFinger);
    assert_eq!(route(Pinch, &free(2)), Route::Pinch);
    assert_eq!(route(Hold, &free(3)), Route::Forward, "nothing moving: a hold is the client's");
    assert_eq!(route(Hold, &RouteInput { momentum: true, ..free(2) }), Route::StopMomentum);
}

#[test]
fn other_finger_counts_are_the_clients() {
    assert_eq!(route(Swipe, &free(2)), Route::Forward);
    assert_eq!(route(Swipe, &free(5)), Route::Forward);
    assert_eq!(route(Pinch, &free(3)), Route::Forward);
}

#[test]
fn the_lock_wins_then_the_hud() {
    let locked = RouteInput { locked: true, over_hud: true, momentum: true, ..free(3) };
    for kind in [Swipe, Pinch, Hold] {
        assert_eq!(route(kind, &locked), Route::Forward, "to the lock surface, or nowhere");
    }
    let hud = RouteInput { over_hud: true, constrained: true, ..free(3) };
    assert_eq!(route(Swipe, &hud), Route::Drop);
    assert_eq!(route(Pinch, &RouteInput { over_hud: true, ..free(2) }), Route::Drop);
}

#[test]
fn disabled_or_constrained_forwards_everything() {
    for i in [RouteInput { enabled: false, ..free(3) }, RouteInput { constrained: true, ..free(3) }] {
        assert_eq!(route(Swipe, &i), Route::Forward);
        assert_eq!(route(Swipe, &RouteInput { fingers: 4, ..i }), Route::Forward);
        assert_eq!(route(Pinch, &RouteInput { fingers: 2, ..i }), Route::Forward);
        assert_eq!(route(Hold, &RouteInput { momentum: true, ..i }), Route::Forward);
    }
}

#[test]
fn a_raised_window_keeps_the_world_still_but_not_the_switcher() {
    let modal = RouteInput { modal: true, momentum: true, ..free(3) };
    assert_eq!(route(Swipe, &modal), Route::Forward);
    assert_eq!(route(Pinch, &RouteInput { fingers: 2, world_modifier: true, ..modal }), Route::Forward);
    assert_eq!(route(Hold, &modal), Route::Forward);
    assert_eq!(route(Swipe, &RouteInput { fingers: 4, ..modal }), Route::FourFinger);
}

#[test]
fn a_pinch_over_a_window_is_the_apps_unless_the_world_modifier_is_held() {
    let over = RouteInput { over_window: true, ..free(2) };
    assert_eq!(route(Pinch, &over), Route::Forward);
    assert_eq!(route(Pinch, &RouteInput { world_modifier: true, ..over }), Route::Pinch);
    assert_eq!(route(Swipe, &RouteInput { fingers: 3, ..over }), Route::Pan, "three fingers always pan");
}

#[test]
fn the_axis_is_picked_past_the_threshold_by_the_larger_component() {
    assert_eq!(axis_lock((30.0, 20.0)), None);
    assert_eq!(axis_lock((35.0, 25.0)), Some(SwipeAxis::Horizontal));
    assert_eq!(axis_lock((-10.0, 45.0)), Some(SwipeAxis::Vertical));
}

#[test]
fn swiping_left_steps_forward_every_160_after_40() {
    assert_eq!(switch_target(0.0), 0);
    assert_eq!(switch_target(-40.0), 0);
    assert_eq!(switch_target(-41.0), 1);
    assert_eq!(switch_target(-199.0), 1);
    assert_eq!(switch_target(-201.0), 2);
    assert_eq!(switch_target(-361.0), 3);
    assert_eq!(switch_target(41.0), -1, "right steps back");
    assert_eq!(switch_target(250.0), -2);
}

#[test]
fn the_release_speed_is_the_last_50ms() {
    let x = |v: f32| Vector3::new(v, 0.0, 0.0);
    // Slow at first, then 0.1 per 10 ms for the last 40 ms: 10 units/s.
    let samples = [(0, 100, x(5.0)), (100, 110, x(0.1)), (110, 120, x(0.1)), (120, 130, x(0.1)), (130, 140, x(0.1))];
    let v = release_velocity(&samples, 145);
    assert!((v.x - 10.0).abs() < 1e-3, "{v:?}");
    assert_eq!(release_velocity(&samples, 300), Vector3::zero(), "fingers that stopped don't throw");
    assert_eq!(release_velocity(&[], 10), Vector3::zero());
}

#[test]
fn a_pinch_to_twice_the_size_halves_the_distance_to_the_pivot() {
    let pivot = Vector3::new(1.0, 0.5, 0.0);
    let mut c = CameraController::default();
    let eye = |c: &CameraController| c.pan + Vector3::new(0.0, 0.0, 3.0) * c.zoom;
    let before = (eye(&c) - pivot).magnitude();
    // Scale grows 1.0 -> 1.5 -> 2.0 over two updates.
    for (last, now) in [(1.0, 1.5), (1.5, 2.0)] {
        c.zoom_toward(pivot, pinch_steps(last, now, 1.0, 0.1), 0.1);
    }
    let after = (eye(&c) - pivot).magnitude();
    assert!((after / before - 0.5).abs() < 1e-4, "{after} vs {before}");
    // pinch_speed scales the exponent.
    let doubled = pinch_steps(1.0, 2.0, 2.0, 0.1);
    assert!((doubled - 2.0 * pinch_steps(1.0, 2.0, 1.0, 0.1)).abs() < 1e-4);
    assert!(pinch_steps(1.0, 0.5, 1.0, 0.1) < 0.0, "pinching in zooms out");
}

#[test]
fn a_pixel_spans_more_world_further_away() {
    let near = units_per_pixel(1.0, 45.0, 1000.0);
    assert!((units_per_pixel(2.0, 45.0, 1000.0) - 2.0 * near).abs() < 1e-7);
    // The whole screen height at depth d is 2 d tan(fovy/2).
    assert!((near * 1000.0 - 2.0 * (22.5f32).to_radians().tan()).abs() < 1e-5);
}

#[test]
fn the_world_follows_the_fingers() {
    let (right, up) = (Vector3::unit_x(), Vector3::unit_y());
    // Fingers right and down: the camera goes left and up, so the world moves right and down.
    let d = pan_delta((10.0, 5.0), right, up, 0.01, 1.0);
    assert!((d - Vector3::new(-0.1, 0.05, 0.0)).magnitude() < 1e-6, "{d:?}");
    assert!((pan_delta((10.0, 0.0), right, up, 0.01, 2.0).x + 0.2).abs() < 1e-6);
}
