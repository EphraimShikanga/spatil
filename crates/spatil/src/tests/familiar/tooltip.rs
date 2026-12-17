use super::*;

fn zone(w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((0, 0).into(), (w, h).into())
}

#[test]
fn a_tooltip_sits_to_the_right_when_there_is_room() {
    let placed = place([100.0, 100.0, 26.0, 26.0], 80.0, 24.0, zone(800, 600));
    assert!(placed[0] >= 126.0 + GAP - 0.01);
}

#[test]
fn a_tooltip_flips_left_rather_than_overflow_the_zone() {
    let placed = place([760.0, 300.0, 26.0, 26.0], 120.0, 24.0, zone(800, 600));
    assert!(placed[0] < 760.0, "flipped to the roomier side");
    assert!(placed[0] >= 0.0);
    assert!(placed[0] + placed[2] <= 800.0);
}

#[test]
fn a_tooltip_is_centred_on_its_anchor() {
    let placed = place([100.0, 200.0, 26.0, 26.0], 80.0, 24.0, zone(800, 600));
    let anchor_centre = 200.0 + 13.0;
    assert!((placed[1] + 12.0 - anchor_centre).abs() < 0.01);
}

#[test]
fn a_tooltip_never_leaves_the_zone_vertically() {
    let top = place([100.0, 0.0, 26.0, 26.0], 80.0, 40.0, zone(800, 600));
    assert!(top[1] >= 0.0);
    let bottom = place([100.0, 590.0, 26.0, 26.0], 80.0, 40.0, zone(800, 600));
    assert!(bottom[1] + bottom[3] <= 600.0);
}

#[test]
fn a_zone_smaller_than_the_tooltip_still_yields_a_sane_rect() {
    let placed = place([10.0, 10.0, 26.0, 26.0], 400.0, 200.0, zone(100, 100));
    assert!(placed[0] >= 0.0 && placed[1] >= 0.0);
}
