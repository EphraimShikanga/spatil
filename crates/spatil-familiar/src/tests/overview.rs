use super::*;
use crate::sample::control as design_fixture;

#[test]
fn the_overview_is_as_tall_as_the_design() {
    assert_eq!(height(&design_fixture(), 0), 509.0);
    assert_eq!(height(&design_fixture(), 2), 509.0 + 98.0 + 14.0, "two rows, 6 apart");
    let mut bare = design_fixture();
    bare.tray.clear();
    bare.brightness = None;
    assert_eq!(height(&bare, 0), 509.0 - 46.0 - 38.0, "no tray row, one slider row");
}

#[test]
fn sections_sit_where_main_spec_puts_them() {
    let card = [48.0, 299.0, 380.0, 509.0];
    let tops: Vec<f32> = tops(Corner::BottomRight, card, &design_fixture(), 0).iter().map(|(_, y)| y - card[1]).collect();
    assert_eq!(tops, vec![16.0, 62.0, 136.0, 274.0, 353.0, 441.0]);
}

#[test]
fn top_corners_stack_from_the_orb() {
    let card = [12.0, 12.0, 380.0, 509.0];
    let order: Vec<Section> = tops(Corner::TopLeft, card, &design_fixture(), 0).into_iter().map(|(s, _)| s).collect();
    assert_eq!(order.first(), Some(&Section::Foot));
    assert_eq!(order.last(), Some(&Section::Tray));
    assert_eq!(tops(Corner::TopLeft, card, &design_fixture(), 0)[0].1, 24.0, "the foot's orb is the closed orb");
}

#[test]
fn battery_detail_reads_like_the_design() {
    use crate::control::Battery;
    assert_eq!(battery_detail(&Battery { percent: 72, seconds: Some(15000) }), "72% · 4h 10m");
    assert_eq!(battery_detail(&Battery { percent: 72, seconds: None }), "72%");
}

#[test]
fn apps_come_first_and_every_place_is_still_reached() {
    assert_eq!(destinations(true)[0], Target::Apps);
    assert!(!destinations(true).contains(&Target::Destination(Destination::Calendar)), "the date leads there");
    assert_eq!(destinations(false), Destination::ALL.map(Target::Destination));
}
