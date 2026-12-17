use super::*;

#[test]
fn an_upright_cursor_puts_its_hotspot_on_the_pointer() {
    let d = CursorDraw::upright(CursorSource::Theme("x".into()), (100.0, 50.0), (24.0, 24.0), (4.0, 2.0));
    assert_eq!(d.corners, [[96.0, 48.0], [120.0, 48.0], [120.0, 72.0], [96.0, 72.0]]);
}

#[test]
fn turning_and_shrinking_keep_the_hotspot_fixed() {
    let d = CursorDraw::posed(CursorSource::Theme("x".into()), (10.0, 10.0), (20.0, 20.0), (0.0, 0.0), 1.0, 0.5, 1.0);
    assert_eq!(d.corners[0], [10.0, 10.0]);
    let edge = (d.corners[1][0] - 10.0).hypot(d.corners[1][1] - 10.0);
    assert!((edge - 10.0).abs() < 1e-4, "{edge}");
}
