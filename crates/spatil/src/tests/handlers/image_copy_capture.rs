use super::*;

#[test]
fn a_time_is_split_across_the_wire() {
    assert_eq!(wire_time(Duration::new(5, 7)), (0, 5, 7));
    assert_eq!(wire_time(Duration::new((3 << 32) + 9, 1)), (3, 9, 1));
}
