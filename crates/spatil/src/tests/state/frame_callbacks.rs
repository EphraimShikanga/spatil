use super::*;

#[test]
fn hidden_windows_share_their_moments() {
    assert_eq!(since_the_moment(Duration::ZERO), Duration::ZERO);
    assert_eq!(since_the_moment(Duration::from_millis(1250)), Duration::from_millis(250));
    assert_eq!(since_the_moment(Duration::from_millis(86_400_999)), Duration::from_millis(999));
}
