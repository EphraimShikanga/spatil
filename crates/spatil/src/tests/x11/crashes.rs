use super::*;

#[test]
fn each_crash_in_a_row_waits_twice_as_long_up_to_a_minute() {
    let (mut crashes, now) = (Crashes::default(), Instant::now());
    let waits: Vec<u64> = (0..9).map(|_| crashes.add(now, now, false).0.as_secs()).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
}

#[test]
fn that_none_opens_is_said_once_in_a_row() {
    let (mut crashes, now) = (Crashes::default(), Instant::now());
    assert_eq!([crashes.add(now, now, false).1, crashes.add(now, now, false).1], [true, false]);
}

#[test]
fn after_a_good_minute_it_starts_over() {
    let (mut crashes, began) = (Crashes::default(), Instant::now());
    crashes.add(began, began, false);
    crashes.add(began, began, false);
    assert_eq!(crashes.add(began, began + WAS_FINE, false), (FIRST, true));
}

#[test]
fn windows_that_went_are_always_said_and_hide_nothing_else() {
    let (mut crashes, now) = (Crashes::default(), Instant::now());
    let says = [true, true, false, false, true].map(|took_windows| crashes.add(now, now, took_windows).1);
    assert_eq!(says, [true, true, true, false, true]);
}
