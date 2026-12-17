use super::*;

fn p(x: f64, y: f64) -> Point<f64, Logical> {
    (x, y).into()
}

#[test]
fn two_fingers_give_their_midpoint_gap_and_angle() {
    let two = pair(p(100.0, 100.0), p(200.0, 100.0));
    assert_eq!(two.mid, p(150.0, 100.0));
    assert!((two.gap - 100.0).abs() < 1e-9);
    assert!(two.angle.abs() < 1e-9);
    // Screen y grows downward, so turning the line clockwise raises its angle.
    let turned = pair(p(100.0, 100.0), p(100.0, 200.0));
    assert!((turned.angle - 90.0).abs() < 1e-9);
}

#[test]
fn a_twist_takes_the_short_way_round() {
    assert!((twist(10.0, 30.0) - 20.0).abs() < 1e-9);
    assert!((twist(170.0, -170.0) - 20.0).abs() < 1e-9);
    assert!((twist(-170.0, 170.0) + 20.0).abs() < 1e-9);
}

#[test]
fn spreading_to_twice_the_gap_zooms_like_the_touchpad_pinch_at_scale_two() {
    let (before, after) = (pair(p(0.0, 0.0), p(100.0, 0.0)), pair(p(-50.0, 0.0), p(150.0, 0.0)));
    let fingers = pinch_steps(before.gap, after.gap, 1.0, 0.1);
    let touchpad = pinch_steps(1.0, 2.0, 1.0, 0.1);
    assert!((fingers - touchpad).abs() < 1e-5);
    assert!(fingers > 0.0, "spreading moves in");
    assert_eq!(before.mid, after.mid, "a symmetric spread does not pan");
}
