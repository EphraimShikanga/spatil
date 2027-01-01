use super::*;

fn app(windows: usize, since: Instant) -> App {
    App { owner: Owner::X11(7), name: "Writer".into(), asked: None, windows, fewest: windows, since, returns: 0, is: AppIs::Asked }
}

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn windows_are_asked_one_at_a_time_the_newest_first() {
    let now = Instant::now();
    let mut app = app(3, now);
    assert_eq!(app.next(&[4, 6, 9], now), Some(9));
    assert_eq!(app.next(&[4, 6, 9], now), None, "it was asked");
    assert_eq!(app.next(&[4, 6], now), Some(6), "the next one only when that one is gone");
    assert_eq!(app.next(&[4], now), Some(4));
    assert_eq!(app.next(&[], now), None);
}

/// "Save changes?" is a new window. Asked to close too, it would take itself for cancelled.
#[test]
fn a_question_an_app_asks_back_is_left_alone() {
    let now = Instant::now();
    let mut app = app(1, now);
    assert_eq!(app.next(&[4], now), Some(4));
    assert_eq!(app.next(&[4, 11], now), None);
    assert_eq!(app.next(&[11], now), Some(11), "without its window it is one like the others");
}

#[test]
fn an_app_has_three_seconds_for_each_of_its_windows() {
    let now = Instant::now();
    let mut app = app(2, now);
    app.next(&[4, 6], now);
    app.look(false, now + 2 * SECOND);
    assert_eq!(app.is, AppIs::Asked);
    app.next(&[4], now + 2 * SECOND);
    app.look(false, now + 4 * SECOND);
    assert_eq!(app.is, AppIs::Asked, "one of them went");
    app.next(&[4], now + 5 * SECOND);
    app.look(false, now + 5 * SECOND);
    assert_eq!(app.is, AppIs::Stays);
    app.look(true, now + 5 * SECOND);
    assert_eq!(app.is, AppIs::Frozen);
    app.next(&[], now + 9 * SECOND);
    app.look(true, now + 9 * SECOND);
    assert_eq!(app.is, AppIs::Closed);
}

#[test]
fn one_that_opens_a_window_for_each_that_closes_is_still_open() {
    let now = Instant::now();
    let mut app = app(1, now);
    for i in 0..40 {
        let at = now + Duration::from_millis(100) * i;
        assert_eq!(app.next(&[i + 1], at), Some(i + 1));
        app.look(false, at);
    }
    assert_eq!(app.is, AppIs::Stays);
}

#[test]
fn one_that_comes_back_has_time_anew_but_not_for_ever() {
    let now = Instant::now();
    let mut app = app(1, now);
    let mut said = Vec::new();
    for i in 1..=4 {
        let at = now + 10 * SECOND * i;
        app.next(&[], at);
        app.look(false, at);
        app.comes_back(1, at);
        app.next(&[i], at);
        app.look(false, at);
        said.push(app.is);
    }
    assert_eq!(said, [AppIs::Asked, AppIs::Asked, AppIs::Stays, AppIs::Stays]);
}

#[test]
fn it_looks_again_when_something_is_due_and_at_least_once_a_second() {
    let now = Instant::now();
    let mut closing = Closing::new(SessionAction::ShutDown);
    assert_eq!(closing.due(now), now + LOOKS);
    closing.apps.push(app(1, now - Duration::from_millis(2900)));
    assert_eq!(closing.due(now), now + Duration::from_millis(100));
    closing.stage = Stage::Ends { until: now + A_FRAME };
    assert_eq!(closing.due(now), now + A_FRAME);
}

#[test]
fn who_holds_it_back_starts_with_a_capital() {
    assert_eq!(capitalized("packagekit"), "Packagekit");
    assert_eq!(capitalized(""), "Something");
}
