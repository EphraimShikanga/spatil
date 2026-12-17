use super::*;

fn zone(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

#[test]
fn each_corner_insets_from_its_own_two_edges() {
    let screen = zone(0, 0, 1920, 1080);
    let at = |c| corner_rect(screen, c, 56.0, 20.0).expect("fits");

    assert_eq!(at(Corner::TopLeft).loc, (20, 20).into());
    assert_eq!(at(Corner::TopRight).loc, (1920 - 20 - 56, 20).into());
    assert_eq!(at(Corner::BottomLeft).loc, (20, 1080 - 20 - 56).into());
    assert_eq!(
        at(Corner::BottomRight).loc,
        (1920 - 20 - 56, 1080 - 20 - 56).into()
    );
    assert_eq!(at(Corner::TopLeft).size, (56, 56).into());
}

#[test]
fn an_exclusive_zone_pushes_the_orb_out_of_a_bar() {
    let free = zone(0, 40, 1920, 1040);
    let top = corner_rect(free, Corner::TopRight, 56.0, 20.0).expect("fits");
    assert_eq!(top.loc.y, 60, "the orb must clear the bar, not overlap it");

    let bottom = corner_rect(free, Corner::BottomRight, 56.0, 20.0).expect("fits");
    assert_eq!(bottom.loc.y, 40 + 1040 - 20 - 56);
}

#[test]
fn an_area_too_small_for_the_orb_yields_nothing() {
    assert!(corner_rect(zone(0, 0, 80, 800), Corner::TopLeft, 56.0, 20.0).is_none());
    assert!(corner_rect(zone(0, 0, 800, 80), Corner::TopLeft, 56.0, 20.0).is_none());
    assert!(corner_rect(zone(0, 0, 0, 0), Corner::TopLeft, 56.0, 20.0).is_none());
}

#[test]
fn corner_names_parse_case_and_separator_insensitively() {
    assert_eq!(Corner::parse("bottom_right"), Some(Corner::BottomRight));
    assert_eq!(Corner::parse("Bottom-Right"), Some(Corner::BottomRight));
    assert_eq!(Corner::parse(" TOPLEFT "), Some(Corner::TopLeft));
    assert_eq!(Corner::parse("middle"), None);
}

fn pose(ambient: f32) -> Flight {
    flight_pose(
        ambient,
        (100.0, 100.0),
        (1000.0, 900.0),
        28.0,
        std::f32::consts::FRAC_PI_2,
    )
}

#[test]
fn an_active_session_leaves_the_real_cursor_alone() {
    let f = pose(0.0);
    assert!(!f.hide_real_cursor, "the real cursor must stay visible when active");
    assert_eq!(f.hand, 0.0, "no second hand while the user is active");
    assert_eq!(f.cursor_pos, (100.0, 100.0), "the drawn arrow starts at the pointer");
}

#[test]
fn going_idle_flies_the_cursor_to_the_second_hand_tip() {
    let start = pose(0.02);
    assert!(start.hide_real_cursor, "the real cursor hides as soon as the flight starts");
    let d0 = (start.cursor_pos.0 - 100.0).hypot(start.cursor_pos.1 - 100.0);
    assert!(d0 < 20.0, "the flight begins at the pointer, moved {d0}");

    let mid = pose(0.4);
    assert!(
        mid.cursor_pos.0 > start.cursor_pos.0 && mid.cursor_pos.1 > start.cursor_pos.1,
        "the arrow travels toward the orb",
    );

    let end = pose(1.0);
    let tip = (1000.0 + SECOND_HAND * 28.0, 900.0);
    assert!((end.cursor_pos.0 - tip.0).abs() < 0.01, "{:?}", end.cursor_pos);
    assert!((end.cursor_pos.1 - tip.1).abs() < 0.01, "{:?}", end.cursor_pos);
    assert!(end.hand > 0.99, "hand {}", end.hand);
    assert!(end.arrow_alpha < 0.01, "the arrow must be gone once the hand is formed");
}

#[test]
fn the_arrow_and_the_hand_never_both_show_fully() {
    for i in 0..=20 {
        let f = pose(i as f32 / 20.0);
        let total = f.arrow_alpha + f.hand;
        assert!((total - 1.0).abs() < 0.001, "at {i}: arrow+hand = {total}");
    }
}

#[test]
fn the_arrow_turns_the_short_way_round() {
    let late = flight_pose(1.0, (0.0, 0.0), (500.0, 500.0), 28.0, TAU * 55.0 / 60.0);
    assert!(late.arrow_angle < 0.0, "angle {}", late.arrow_angle);
    assert!(late.arrow_angle.abs() < std::f32::consts::PI, "angle {}", late.arrow_angle);
}

#[test]
fn a_dragged_orb_snaps_to_whichever_corner_it_is_nearest() {
    let screen = zone(0, 0, 1920, 1080);
    assert_eq!(nearest_corner((10.0, 10.0), screen), Corner::TopLeft);
    assert_eq!(nearest_corner((1900.0, 10.0), screen), Corner::TopRight);
    assert_eq!(nearest_corner((10.0, 1070.0), screen), Corner::BottomLeft);
    assert_eq!(nearest_corner((1900.0, 1070.0), screen), Corner::BottomRight);
    assert_eq!(
        nearest_corner((959.0, 539.0), screen),
        Corner::TopLeft,
        "just inside both midlines stays in the top-left quadrant",
    );
}

#[test]
fn snapping_is_measured_against_the_free_area_not_the_screen() {
    let free = zone(0, 400, 1920, 680);
    assert_eq!(nearest_corner((100.0, 500.0), free), Corner::TopLeft);
    assert_eq!(nearest_corner((100.0, 1000.0), free), Corner::BottomLeft);
}

#[test]
fn a_dragged_orb_cannot_leave_its_zone() {
    let free = zone(0, 40, 1920, 1040);
    assert_eq!(clamp_orb((-500.0, -500.0), 56.0, free), (0.0, 40.0));
    assert_eq!(
        clamp_orb((9000.0, 9000.0), 56.0, free),
        (1920.0 - 56.0, 40.0 + 1040.0 - 56.0),
    );
    assert_eq!(clamp_orb((300.0, 300.0), 56.0, free), (300.0, 300.0));
}

#[test]
fn a_zone_smaller_than_the_orb_still_yields_a_position_inside_it() {
    let tiny = zone(10, 10, 20, 20);
    let (x, y) = clamp_orb((-100.0, -100.0), 56.0, tiny);
    assert_eq!((x, y), (10.0, 10.0), "clamping must not invert its own bounds");
}

#[test]
fn corner_names_round_trip_through_their_saved_form() {
    for corner in [
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ] {
        assert_eq!(Corner::parse(corner.as_str()), Some(corner));
    }
}

#[test]
fn a_quick_still_press_is_a_click() {
    let press = Press::Pending.advance(120.0, 2.0, true);
    assert_eq!(press, Press::Pending, "released now, this toggles the card");
}

#[test]
fn holding_still_for_300ms_talks() {
    assert_eq!(Press::Pending.advance(299.0, 0.0, true), Press::Pending);
    assert_eq!(Press::Pending.advance(300.0, 3.0, true), Press::Hold);
}

#[test]
fn moving_past_the_slop_first_drags() {
    assert_eq!(Press::Pending.advance(80.0, TAP_SLOP + 0.5, true), Press::Drag);
    assert_eq!(
        Press::Pending.advance(400.0, TAP_SLOP + 0.5, true),
        Press::Drag,
        "a press that already travelled is a drag, however long it took",
    );
}

#[test]
fn hold_and_drag_latch() {
    assert_eq!(Press::Hold.advance(900.0, 200.0, true), Press::Hold, "talking never drags");
    assert_eq!(Press::Drag.advance(900.0, 0.0, true), Press::Drag, "a drag never talks");
}

#[test]
fn a_long_press_stays_a_click_while_the_agent_is_busy() {
    assert_eq!(Press::Pending.advance(2000.0, 0.0, false), Press::Pending);
}
