use super::*;

#[test]
fn blur_grows_with_the_gap_either_side_and_stops_at_its_most() {
    assert_eq!(blur(0.0), 0.0);
    assert!((blur(1.0) - BLUR_PER_UNIT).abs() < 1e-6);
    assert_eq!(blur(-1.0), blur(1.0));
    assert_eq!(blur(50.0), MAX_BLUR);
}

#[test]
fn the_focus_pull_arrives_and_does_not_depend_on_the_frame_rate() {
    let once = pull_focus(0.0, 2.0, 1.0 / 60.0);
    let twice = pull_focus(pull_focus(0.0, 2.0, 1.0 / 120.0), 2.0, 1.0 / 120.0);
    assert!((once - twice).abs() < 1e-5);
    assert!(once > 0.0 && once < 2.0);
    assert!((pull_focus(0.0, 2.0, 2.0) - 2.0).abs() < 1e-3);
    assert_eq!(pull_focus(1.0, 2.0, -1.0), 1.0, "time never runs backwards");
}

#[test]
fn the_peek_clears_what_stands_in_front_of_the_farthest_row() {
    assert!(see_through(1.0, 2.0));
    assert!(!see_through(2.0, 2.0));
    assert!(!see_through(2.0 - XRAY_MARGIN * 0.5, 2.0), "the back row itself stays");
}
