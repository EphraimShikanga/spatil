use super::*;

#[test]
fn closing_the_lid_does_what_lid_close_says() {
    assert_eq!(lid_close_acts(LidClose::Suspend), &[] as &[LidAct]);
    assert_eq!(lid_close_acts(LidClose::Lock), &[LidAct::Lock, LidAct::ScreenOff]);
    assert_eq!(lid_close_acts(LidClose::ScreenOff), &[LidAct::ScreenOff]);
    assert_eq!(lid_close_acts(LidClose::Ignore), &[] as &[LidAct]);
}

#[test]
fn every_mode_but_suspend_holds_the_lid_inhibitor() {
    assert!(!lid_inhibited(LidClose::Suspend));
    assert!(lid_inhibited(LidClose::Lock));
    assert!(lid_inhibited(LidClose::ScreenOff));
    assert!(lid_inhibited(LidClose::Ignore));
}

#[test]
fn time_asleep_reads_in_the_largest_two_units() {
    assert_eq!(asleep_text(Duration::from_secs(40)), "40s");
    assert_eq!(asleep_text(Duration::from_secs(12 * 60 + 5)), "12m 05s");
    assert_eq!(asleep_text(Duration::from_secs(3600 + 2 * 60 + 59)), "1h 02m");
    assert_eq!(asleep_text(Duration::from_secs(26 * 3600)), "26h 00m");
}
