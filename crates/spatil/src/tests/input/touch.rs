use super::*;

fn p(x: f64, y: f64) -> Point<f64, Logical> {
    (x, y).into()
}

#[test]
fn two_fingers_give_their_midpoint_and_gap() {
    let two = pair(p(100.0, 100.0), p(200.0, 100.0));
    assert_eq!(two.mid, p(150.0, 100.0));
    assert!((two.gap - 100.0).abs() < 1e-9);
}

#[test]
fn spreading_to_twice_the_gap_steps_like_the_touchpad_pinch_at_scale_two() {
    let (before, after) = (pair(p(0.0, 0.0), p(100.0, 0.0)), pair(p(-50.0, 0.0), p(150.0, 0.0)));
    let fingers = pinch_step(before.gap, after.gap, 2.0);
    let touchpad = pinch_step(1.0, 2.0, 2.0);
    assert!((fingers - touchpad).abs() < 1e-5);
    assert!(fingers > 0.0, "spreading steps closer");
    assert_eq!(before.mid, after.mid, "a symmetric spread does not sidestep");
}
