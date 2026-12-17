use super::*;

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
