use super::*;

#[test]
fn claim_follows_the_backend_the_flag_and_the_own_shell_setting() {
    assert!(wants_claim(false, false, true), "DRM claims");
    assert!(!wants_claim(true, false, true), "nested only watches");
    assert!(wants_claim(true, true, true), "nested with --own-notifications claims");
    assert!(!wants_claim(false, true, false), "never under 'Use my own shell instead'");
}

#[test]
fn midnight_is_counted_from_local_time() {
    let stamp = Stamp { unix_ms: 59_000, date: (2026, 11, 29), hour: 23, minute: 59 };
    assert_eq!(until_midnight(&stamp), Duration::from_secs(2));
}
