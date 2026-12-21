use super::*;

const HOLD: f32 = 0.1;

#[test]
fn with_no_stops_a_push_is_plain() {
    let mut held = None;
    assert_eq!(through_detents(3.0, 0.5, &[], &mut held, HOLD), 3.5);
    assert_eq!(through_detents(3.0, -0.5, &[], &mut held, HOLD), 2.5);
    assert_eq!(held, None);
}

#[test]
fn a_push_stops_at_a_detent_and_gathers_there() {
    let mut held = None;
    assert_eq!(through_detents(3.0, 0.3, &[3.25], &mut held, HOLD), 3.25);
    assert!((held.unwrap() - 0.05).abs() < 1e-6);
    // Not yet past the hold: still there.
    assert_eq!(through_detents(3.25, 0.04, &[3.25], &mut held, HOLD), 3.25);
    // Past it: it moves on by what is left over.
    let to = through_detents(3.25, 0.03, &[3.25], &mut held, HOLD);
    assert!((to - 3.27).abs() < 1e-5, "{to}");
    assert_eq!(held, None);
}

#[test]
fn a_fast_push_goes_through_a_detent() {
    let mut held = None;
    let to = through_detents(3.0, 1.0, &[3.25], &mut held, HOLD);
    assert!((to - 3.9).abs() < 1e-5, "{to}");
    assert_eq!(held, None);
}

#[test]
fn pulling_back_leaves_a_detent_the_other_way() {
    let mut held = None;
    through_detents(3.0, 0.3, &[3.25], &mut held, HOLD);
    assert_eq!(through_detents(3.25, -0.1, &[3.25], &mut held, HOLD), 3.25);
    let to = through_detents(3.25, -0.1, &[3.25], &mut held, HOLD);
    assert!((to - 3.2).abs() < 1e-5, "{to}");
}

#[test]
fn the_depth_it_starts_at_does_not_hold_it() {
    let mut held = None;
    assert_eq!(through_detents(3.0, 0.02, &[3.0], &mut held, HOLD), 3.02);
    assert_eq!(held, None);
}

#[test]
fn it_stops_at_the_nearest_detent_first() {
    let mut held = None;
    assert_eq!(through_detents(3.0, 0.25, &[3.4, 3.2], &mut held, HOLD), 3.2);
    let mut held = None;
    assert_eq!(through_detents(3.0, -0.15, &[2.6, 2.9, 3.4], &mut held, HOLD), 2.9);
}
