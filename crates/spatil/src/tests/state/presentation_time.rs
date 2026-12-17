use super::*;

#[test]
fn the_refresh_is_the_mode_period() {
    assert_eq!(refresh_period(60_000), Refresh::Fixed(Duration::from_nanos(16_666_666)));
    assert_eq!(refresh_period(144_000), Refresh::Fixed(Duration::from_nanos(6_944_444)));
    assert_eq!(refresh_period(0), Refresh::Unknown);
}
