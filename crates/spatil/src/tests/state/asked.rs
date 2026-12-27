use super::*;

const APP: u32 = 40;
const SHELL: u32 = 41;
const OTHER: u32 = 50;

#[test]
fn a_program_you_started_answers_once() {
    let now = Instant::now();
    let mut asking = Asking::default();
    asking.note_start(SHELL, now);
    assert!(!asking.answers(&[OTHER], None, now));
    assert!(asking.answers(&[APP, SHELL, 1], None, now));
    assert!(!asking.answers(&[APP, SHELL, 1], None, now));
}

#[test]
fn a_program_that_took_too_long_no_longer_answers() {
    let now = Instant::now();
    let mut asking = Asking::default();
    asking.note_start(SHELL, now);
    assert!(!asking.answers(&[APP, SHELL], None, now + LAUNCH_LIFETIME));
}

#[test]
fn a_window_of_the_app_in_use_needs_a_recent_press() {
    let now = Instant::now();
    let mut asking = Asking::default();
    assert!(!asking.answers(&[APP], Some(APP), now));
    asking.note_press(now);
    assert!(asking.answers(&[OTHER, APP], Some(APP), now));
    assert!(!asking.answers(&[OTHER], Some(APP), now));
    assert!(!asking.answers(&[APP], Some(APP), now + PRESS_LIFETIME));
}
