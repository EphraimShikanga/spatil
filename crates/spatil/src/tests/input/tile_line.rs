use super::*;

const LEFT: Area = Area { x: 8, y: 8, w: 400, h: 600 };
const RIGHT: Area = Area { x: 416, y: 8, w: 400, h: 600 };
const LINES: [(Line, Area); 1] = [(Line::Upright, Area { x: 408, y: 8, w: 8, h: 600 })];

fn edges(name: &str) -> Edges {
    let has = |side: &str| name.contains(side);
    Edges { left: has("left"), right: has("right"), top: has("top"), bottom: has("bottom") }
}

#[test]
fn an_apps_own_edge_finds_the_line_beside_it() {
    assert_eq!(beside(&LEFT, edges("right"), &LINES), Some(LINES[0]));
    assert_eq!(beside(&LEFT, edges("bottom right"), &LINES), Some(LINES[0]));
    assert_eq!(beside(&RIGHT, edges("left"), &LINES), Some(LINES[0]));
}

#[test]
fn an_edge_of_the_glass_has_no_line() {
    assert_eq!(beside(&LEFT, edges("left"), &LINES), None);
    assert_eq!(beside(&RIGHT, edges("top right"), &LINES), None);
}

#[test]
fn the_side_away_from_the_line_stays_still() {
    let at = middle(&LINES[0].1);
    assert_eq!(leaning(&LEFT, Line::Upright, at), (0.0, 0.5));
    assert_eq!(leaning(&RIGHT, Line::Upright, at), (1.0, 0.5));
    let below = Area { y: 316, h: 292, ..RIGHT };
    assert_eq!(leaning(&below, Line::Across(0), (616.0, 312.0)), (0.5, 1.0));
}

#[test]
fn an_app_is_asked_again_only_once_it_has_answered() {
    let mut pace = Pace::default();
    assert!(pace.ready((400, 600)));
    pace.sent(Some(Serial::from(7)));
    assert!(!pace.ready((410, 600)));
    pace.acked(Serial::from(6));
    assert!(pace.waits());
    pace.acked(Serial::from(7));
    assert!(!pace.ready((400, 600)), "the size it has already");
    assert!(pace.ready((410, 600)));
}
