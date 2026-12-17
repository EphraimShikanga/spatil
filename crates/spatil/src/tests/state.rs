use super::*;

#[test]
fn a_launch_claims_the_centre_for_exactly_one_window() {
    let now = Instant::now();
    let mut centred = CentredWindows::default();
    assert!(!centred.take(now), "nothing was launched");

    centred.expect(now, CENTRED_WINDOW_GRACE);
    assert!(centred.take(now), "the launched window takes the centre");
    assert!(!centred.take(now), "a second window it opens does not");
}

#[test]
fn two_launches_claim_two_windows() {
    let now = Instant::now();
    let mut centred = CentredWindows::default();
    centred.expect(now, CENTRED_WINDOW_GRACE);
    centred.expect(now, CENTRED_WINDOW_GRACE);
    assert!(centred.take(now));
    assert!(centred.take(now));
    assert!(!centred.take(now));
}

#[test]
fn an_application_that_never_appears_releases_its_claim() {
    let now = Instant::now();
    let mut centred = CentredWindows::default();
    centred.expect(now, Duration::from_millis(1));
    let later = now + Duration::from_secs(60);
    assert!(!centred.take(later), "a window opened much later is the user's, not ours");
    assert!(!centred.take(now), "the stale claim is dropped, not just skipped");
}
