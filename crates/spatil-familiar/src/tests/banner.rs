use super::*;

const ORB: f32 = 56.0;

fn orb_at(corner: Corner) -> [f32; 4] {
    let (w, h, m) = (1920.0, 1080.0, 20.0);
    match corner {
        Corner::TopLeft => [m, m, ORB, ORB],
        Corner::TopRight => [w - m - ORB, m, ORB, ORB],
        Corner::BottomLeft => [m, h - m - ORB, ORB, ORB],
        Corner::BottomRight => [w - m - ORB, h - m - ORB, ORB, ORB],
    }
}

#[test]
fn the_pill_holds_the_orb_in_its_near_end_for_every_corner() {
    for corner in [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight] {
        let orb = orb_at(corner);
        let pill = anchor(corner, orb, PILL[0], PILL[1]);
        assert!(pill[0] <= orb[0] && orb[0] + ORB <= pill[0] + pill[2], "{corner:?}");
        assert!(pill[1] <= orb[1] && orb[1] + ORB <= pill[1] + pill[3], "{corner:?}");
        let near_x = if matches!(corner, Corner::TopRight | Corner::BottomRight) {
            pill[0] + pill[2] - (orb[0] + ORB)
        } else {
            orb[0] - pill[0]
        };
        assert_eq!(near_x, INSET, "{corner:?}");
    }
}

#[test]
fn pill_text_keeps_clear_of_the_orb() {
    for corner in [Corner::TopLeft, Corner::BottomRight] {
        let orb = orb_at(corner);
        let pill = anchor(corner, orb, PILL[0], PILL[1]);
        let (x, w) = pill_column(corner, pill, ORB_PAD);
        assert!(x + w <= orb[0] || x >= orb[0] + ORB, "{corner:?}: text runs under the orb");
        assert!((w - (PILL[0] - FAR_PAD - ORB_PAD)).abs() < 0.01);
    }
}

#[test]
fn plan_sections_stack_outward_from_the_orb() {
    let plan = PlanText {
        said: vec!["a".into(), "b".into()],
        steps: vec![vec!["one".into()], vec!["two".into()]],
        height: 0.0,
    };
    let bottom = plan_layout(Corner::BottomRight, [0.0, 0.0, PLAN_W, 300.0], &plan, "sans-serif");
    assert!(bottom.said[1] < bottom.steps[0][1] && bottom.steps[1][1] < bottom.buttons[0][1]);
    let top = plan_layout(Corner::TopRight, [0.0, 0.0, PLAN_W, 300.0], &plan, "sans-serif");
    assert!(top.buttons[0][1] < top.steps[0][1] && top.steps[1][1] < top.said[1]);
}

#[test]
fn the_buttons_row_leaves_room_for_the_orb() {
    let plan = PlanText { said: vec!["a".into()], steps: vec![], height: 0.0 };
    let left = plan_layout(Corner::BottomLeft, [0.0, 0.0, PLAN_W, 200.0], &plan, "sans-serif");
    assert!(left.buttons[0][0] >= PLAN_PAD + BUTTONS_ORB_PAD, "buttons start past the orb");
    let right = plan_layout(Corner::BottomRight, [0.0, 0.0, PLAN_W, 200.0], &plan, "sans-serif");
    assert_eq!(right.buttons[0][0], PLAN_PAD);
}
