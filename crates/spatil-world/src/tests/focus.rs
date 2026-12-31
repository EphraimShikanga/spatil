use super::*;

#[test]
fn the_peek_clears_what_stands_in_front_of_the_farthest_row() {
    assert!(see_through(1.0, 2.0));
    assert!(!see_through(2.0, 2.0));
    assert!(!see_through(2.0 - XRAY_MARGIN * 0.5, 2.0), "the back row itself stays");
}
