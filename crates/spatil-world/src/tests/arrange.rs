use super::*;
use cgmath::InnerSpace;

#[test]
fn no_bend_changes_nothing() {
    let home = Vector3::new(0.7, 0.0, -1.2);
    assert_eq!(bend(home, 12.0, [0.0, 1.5], 0.0), (home, 12.0));
}

#[test]
fn a_full_bend_puts_each_window_on_its_circle_facing_the_eye() {
    let centre = [0.0, 1.5];
    let ahead = bend(Vector3::new(0.0, 0.0, -1.0), 0.0, centre, 1.0);
    assert!((ahead.0 - Vector3::new(0.0, 0.0, -1.0)).magnitude() < 1e-6 && ahead.1.abs() < 1e-6, "straight ahead stays");
    let (right, yaw) = bend(Vector3::new(1.0, 0.2, -1.0), 0.0, centre, 1.0);
    let radius = ((right.x - centre[0]).powi(2) + (right.z - centre[1]).powi(2)).sqrt();
    assert!((radius - 2.5).abs() < 1e-5, "it keeps its distance from the eye");
    assert!((right.y - 0.2).abs() < 1e-6 && right.x < 1.0 && right.z > -1.0);
    // Its normal (sin yaw, cos yaw) on the floor points back at the eye.
    let to_eye = [centre[0] - right.x, centre[1] - right.z];
    let n = [yaw.to_radians().sin(), yaw.to_radians().cos()];
    let len = (to_eye[0].powi(2) + to_eye[1].powi(2)).sqrt();
    assert!((n[0] * to_eye[0] + n[1] * to_eye[1]) / len > 0.9999);
    let (left, left_yaw) = bend(Vector3::new(-1.0, 0.2, -1.0), 0.0, centre, 1.0);
    assert!((left.x + right.x).abs() < 1e-6 && (left_yaw + yaw).abs() < 1e-4, "the arc is symmetric");
}

#[test]
fn the_tidy_desk_leaves_what_was_touched_lately_presented_or_minimized() {
    assert!(drifts(TIDY_AFTER_S, false, false));
    assert!(!drifts(TIDY_AFTER_S - 1.0, false, false));
    assert!(!drifts(TIDY_AFTER_S * 2.0, true, false));
    assert!(!drifts(TIDY_AFTER_S * 2.0, false, true));
}
