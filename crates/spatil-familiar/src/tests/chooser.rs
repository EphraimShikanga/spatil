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
