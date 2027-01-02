use super::*;
use crate::time::curve::{EASE, EASE_IN_OUT, EASE_OUT, SETTLES};

#[test]
fn curves_run_from_zero_to_one() {
    for curve in [EASE, EASE_IN_OUT, EASE_OUT, SETTLES] {
        assert!(cubic_bezier(curve, 0.0).abs() < 1e-3);
        assert!((cubic_bezier(curve, 1.0) - 1.0).abs() < 1e-3);
    }
    assert!((cubic_bezier(EASE_IN_OUT, 0.5) - 0.5).abs() < 1e-3, "ease-in-out is symmetric");
}

#[test]
fn a_retargeted_tween_starts_from_where_it_is() {
    let mut t = Tween::new(0.0, 400.0, EASE);
    t.set(1.0);
    let _ = t.tick(200.0);
    let mid = t.value();
    assert!(mid > 0.3 && mid < 1.0, "{mid}");
    t.set(0.0);
    assert!((t.value() - mid).abs() < 1e-6, "no jump on retarget");
    let _ = t.tick(400.0);
    assert_eq!(t.value(), 0.0);
}

#[test]
fn a_spring_scalar_converges_on_its_target() {
    let mut eased = Eased::default();
    for _ in 0..600 {
        let _ = eased.tick(1.0, 220.0, 22.0, 1.0 / 60.0);
    }
    assert!((eased.value - 1.0).abs() < 0.01, "settled at {}", eased.value);

    for _ in 0..600 {
        let _ = eased.tick(0.0, 220.0, 22.0, 1.0 / 60.0);
    }
    assert!(eased.value.abs() < 0.01, "settled at {}", eased.value);
}

#[test]
fn what_has_arrived_asks_for_no_more_frames() {
    let mut eased = Eased::default();
    let frames = (0..600).take_while(|_| eased.tick(1.0, 220.0, 22.0, 1.0 / 60.0)).count();
    assert!((5..180).contains(&frames), "it moved for {frames} frames");
    assert_eq!(eased.value, 1.0);
    assert!(!eased.tick(1.0, 220.0, 22.0, 1.0 / 60.0));
    assert!(eased.tick(0.0, 220.0, 22.0, 1.0 / 60.0), "a new target moves it again");

    let mut tween = Tween::new(0.0, 100.0, EASE);
    assert!(!tween.tick(16.0), "nothing to do yet");
    tween.set(1.0);
    assert!(tween.tick(60.0));
    assert!(!tween.tick(60.0));
    assert_eq!(tween.value(), 1.0);
}
