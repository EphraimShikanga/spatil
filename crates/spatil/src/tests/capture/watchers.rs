use super::*;

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn one_picture_is_not_watching_and_a_second_soon_after_is() {
    assert!(watches(SECOND / 60));
    assert!(watches(SECOND * 30), "a slow time lapse");
    assert!(!watches(SECOND * 61), "two screenshots with a pause between");
}

#[test]
fn a_program_without_a_session_is_done_when_it_asks_no_more() {
    assert!(!over(false, SECOND, Some(SECOND * 10), false));
    assert!(over(false, SECOND * 2, Some(SECOND * 10), false));
    assert!(!over(true, SECOND * 50, Some(SECOND * 60), false), "a still window: it waits for the next picture");
}

#[test]
fn the_light_is_never_only_a_flash() {
    assert!(!over(false, SECOND, Some(SECOND / 10), true));
    assert!(over(false, SECOND, Some(SECOND * 2), true), "an app through the portal says when it ends");
}

#[test]
fn one_screenshot_is_forgotten_in_a_minute() {
    assert!(!over(false, SECOND * 59, None, false));
    assert!(over(true, SECOND * 60, None, false));
}

#[test]
fn a_program_is_named_by_its_file() {
    assert_eq!(as_a_name("wf-recorder"), "Wf-recorder");
    assert_eq!(as_a_name(""), "A program");
}

#[test]
fn the_moment_it_is_looked_at_again_is_when_it_is_over() {
    let asked = Instant::now();
    for (lit, portal) in [(None, false), (Some(SECOND / 10), false), (Some(SECOND * 9), false), (Some(SECOND / 10), true)] {
        let since = lit.map(|ago| asked + SECOND * 9 - ago);
        let at = over_at(false, asked, since, portal).expect("it ends by itself");
        let is_over = |now: Instant| over(false, now - asked, since.map(|lit| now.saturating_duration_since(lit)), portal);
        assert!(is_over(at), "too early for {lit:?}, {portal}");
        assert!(!is_over(at - Duration::from_millis(1)), "too late for {lit:?}, {portal}");
    }
    assert_eq!(over_at(true, asked, Some(asked), false), None, "while it runs nothing ends it");
}
