use super::*;

const CARD: f32 = 352.0;
const PARTS: [f32; 2] = [HEAD, FOOT];

#[test]
fn what_is_in_sight_stays_where_it_is() {
    assert_eq!(brings(30.0, [120.0, 200.0], PARTS, CARD), 30.0);
}

#[test]
fn a_question_below_comes_up_with_its_buttons() {
    let to = brings(0.0, [300.0, 420.0], PARTS, CARD);
    assert_eq!(420.0 - to, CARD - FOOT - ROUND, "its end is just above the orb's row");
    assert!(300.0 - to >= HEAD, "and its first line shows too");
}

#[test]
fn a_question_above_comes_down() {
    assert_eq!(70.0 - brings(200.0, [70.0, 150.0], PARTS, CARD), HEAD + ROUND);
}

#[test]
fn of_one_taller_than_the_card_the_buttons_show() {
    let to = brings(0.0, [60.0, 600.0], PARTS, CARD);
    assert_eq!(600.0 - to, CARD - FOOT - ROUND);
}

#[test]
fn the_bar_reaches_both_ends() {
    let sight = [0.0, 50.0, 380.0, 200.0];
    let (top, end) = (bar(sight, PARTS, 0.0, 300.0), bar(sight, PARTS, 300.0, 300.0));
    assert_eq!(top[1], 54.0);
    assert!((end[1] + end[3] - 246.0).abs() < 1e-3);
    assert!(bar(sight, PARTS, 0.0, 9000.0)[3] >= BAR_LEAST);
}

#[test]
fn the_title_and_the_orb_stay() {
    for corner in [Corner::TopLeft, Corner::BottomRight] {
        for panel in [Panel::Overview, Panel::Sound] {
            let [head, foot] = fixed(corner, panel);
            assert!(head + foot >= FOOT, "{corner:?} {panel:?}");
            assert!(head + foot < LEAST, "{corner:?} {panel:?}: something is left to scroll in");
        }
    }
}
