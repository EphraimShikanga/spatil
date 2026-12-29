use super::*;

#[test]
fn a_long_row_keeps_the_chosen_name_in_sight() {
    let widths = [100.0; 9];
    assert_eq!(in_sight(&widths, 0, 2000.0), 0..9);
    assert_eq!(in_sight(&widths, 0, 300.0), 0..3);
    assert_eq!(in_sight(&widths, 8, 300.0), 6..9);
    let middle = in_sight(&widths, 4, 300.0);
    assert!(middle.contains(&4) && middle.len() == 3);
    assert_eq!(in_sight(&widths, 4, 10.0), 4..5, "it shows even where nothing fits");
    assert_eq!(in_sight(&[], 0, 100.0), 0..0);
}

#[test]
fn a_low_hint_is_near_the_bottom_and_the_row_in_the_middle() {
    assert_eq!(row_top(0.0, 1080.0, 60.0, false), 510.0);
    assert_eq!(row_top(0.0, 1080.0, 60.0, true), 964.0);
    assert_eq!(row_top(30.0, 1050.0, 60.0, true), 964.0, "above a panel's room, wherever the zone starts");
    assert_eq!(row_top(0.0, 100.0, 60.0, true), 20.0, "never above the middle");
}

#[test]
fn a_long_name_is_cut_and_never_lost() {
    let first = |name: &str| name.chars().take(4).collect::<String>();
    assert_eq!(cut("Mail and calendar", first), "Mail");
    assert_eq!(cut("Mail", |_| String::new()), "Mail", "with no fonts to measure with");
}
