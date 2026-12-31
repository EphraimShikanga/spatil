use super::*;

const ZONE: crate::geom::Rect = crate::geom::Rect { x: 0, y: 0, w: 1920, h: 1080 };

fn asked(text: &str) -> Option<(u64, String)> {
    match read(text)? {
        Asked::For { ms, name } => Some((ms / SECOND, name)),
        _ => None,
    }
}

fn length(text: &str) -> Option<u64> {
    asked(text).filter(|(_, name)| name.is_empty()).map(|(seconds, _)| seconds)
}

#[test]
fn a_number_alone_is_minutes() {
    assert_eq!(length("timer 10"), Some(600));
    assert_eq!(length("  Timer   1 "), Some(60));
    assert_eq!(length("timer 0.5"), Some(30));
}

#[test]
fn units_stand_by_their_number_or_after_it() {
    for (text, seconds) in [
        ("timer 90s", 90),
        ("timer 90 seconds", 90),
        ("timer 10m", 600),
        ("timer 10 min", 600),
        ("timer 1h", 3600),
        ("timer 2 hours", 7200),
        ("timer 1h30m", 5400),
        ("timer 1h 30m", 5400),
        ("timer 1h 30", 5400),
        ("timer 1 hour 30 minutes", 5400),
        ("timer 1.5h", 5400),
        ("timer 5m 30", 330),
        ("timer 24h", 86400),
    ] {
        assert_eq!(length(text), Some(seconds), "{text}");
    }
}

#[test]
fn what_follows_is_its_name() {
    assert_eq!(asked("timer 10 tea"), Some((600, "tea".into())));
    assert_eq!(asked("timer 1h 30m Call the Bank"), Some((5400, "Call the Bank".into())));
    assert_eq!(asked("timer 3 minutes 7up"), Some((180, "7up".into())));
}

#[test]
fn what_isnt_a_timer_is_left_to_the_search() {
    for text in ["", "ti", "timber", "timers", "tea timer", "tim 10", "timeshift"] {
        assert_eq!(read(text), None, "{text}");
    }
    assert_eq!(read("tim"), Some(Asked::Timer { whole: false }));
    for text in ["timer", "timer tea", "timer 0", "timer ."] {
        assert_eq!(read(text), Some(Asked::Timer { whole: true }), "{text}");
    }
    assert_eq!(read("timer 25h"), Some(Asked::TooLong));
    assert_eq!(read("timer 99999999999999999999999"), Some(Asked::TooLong));
}

#[test]
fn it_says_how_long_in_words() {
    let timer = TimerRuntime::default();
    let says = |ms: u64, name: &str| timer.says(&TimerRow::Start { ms, name: name.into() })[0].clone();
    assert_eq!(says(10 * MINUTE, ""), "Start a 10 minute timer");
    assert_eq!(says(8 * MINUTE, "tea"), "Start an 8 minute timer for \u{201c}tea\u{201d}");
    assert_eq!(says(11 * HOUR, ""), "Start an 11 hour timer");
    assert_eq!(says(90 * SECOND, ""), "Start a 1 minute 30 second timer");
    assert_eq!([left(330 * SECOND), left(40_001), left(MINUTE), left(HOUR), left(65 * MINUTE)], ["6 minutes", "41 seconds", "1 minute", "1 hour", "1 hour 5 minutes"]);
}

fn shell() -> Shell {
    let mut config = spatil_config::SpatilConfig::default();
    config.animation.enabled = false;
    let mut shell = Shell::new(&config);
    shell.zone = ZONE;
    shell.pointer = crate::geom::Point { x: 960.0, y: 500.0 };
    shell.timer.now = 5_000_000;
    shell
}

fn pass(shell: &mut Shell, ms: u64) {
    shell.timer.now += ms;
    (0..60).for_each(|_| { let _ = shell.tick_orb(16.0); });
}

fn start(shell: &mut Shell, ms: u64) {
    shell.pick_timer(TimerRow::Start { ms, name: String::new() });
}

#[test]
fn the_line_is_as_long_as_what_is_left() {
    let mut shell = shell();
    shell.theme.fades = false;
    assert_eq!(shell.timer_line(), None);
    start(&mut shell, 10 * MINUTE);
    let whole = shell.timer_line().unwrap();
    assert!((whole.len - whole.round.length()).abs() < 1.0 && whole.width == 3.0);
    pass(&mut shell, 9 * MINUTE);
    let tenth = shell.timer_line().unwrap();
    assert!((tenth.len - whole.len / 10.0).abs() < 1.0);
    let middle = |line: &GapLine| line.from + line.len * 0.5;
    assert!((middle(&tenth) - middle(&whole)).abs() < 1e-2, "it ends at the orb's corner");
}

#[test]
fn with_less_motion_the_line_goes_in_steps() {
    let mut shell = shell();
    start(&mut shell, 12 * MINUTE);
    let whole = shell.timer_line().unwrap().len;
    pass(&mut shell, MINUTE - 1);
    assert_eq!(shell.timer_line().unwrap().len, whole);
    pass(&mut shell, 2);
    assert!((shell.timer_line().unwrap().len - whole * 11.0 / 12.0).abs() < 0.1);
}

#[test]
fn the_line_stands_aside_with_the_orb_and_can_be_off() {
    let mut shell = shell();
    start(&mut shell, MINUTE);
    for hide in [|f: &mut Shell| f.stands_aside = true, |f: &mut Shell| f.locked = true, |f: &mut Shell| f.theme.timer_line = false] {
        hide(&mut shell);
        assert_eq!(shell.timer_line(), None);
        (shell.stands_aside, shell.locked, shell.theme.timer_line) = (false, false, true);
    }
    assert!(shell.timer_line().is_some());
}

#[test]
fn time_is_up_stays_until_it_is_closed() {
    let mut shell = shell();
    start(&mut shell, MINUTE);
    pass(&mut shell, MINUTE - 1);
    assert!(!shell.banner.out() && shell.timer.is_running());
    pass(&mut shell, 1);
    assert_eq!(shell.timer_over(), Some("Your 1 minute timer"));
    pass(&mut shell, 24 * HOUR);
    assert!(shell.press_banner());
    pass(&mut shell, 0);
    assert!(shell.timer_over().is_none() && !shell.banner.out());
}

#[test]
fn the_drawer_or_the_card_closes_it_once_it_was_seen() {
    for open in [|f: &mut Shell| f.open_drawer(None), |f: &mut Shell| f.open_orb()] {
        let mut shell = shell();
        start(&mut shell, MINUTE);
        pass(&mut shell, MINUTE);
        open(&mut shell);
        assert_eq!(shell.timer_over(), None);
    }
    let mut shell = shell();
    start(&mut shell, MINUTE);
    shell.open_drawer(None);
    pass(&mut shell, MINUTE);
    assert!(!shell.timer.seen, "it is behind the open drawer");
    shell.close_drawer();
    pass(&mut shell, 0);
    assert!(shell.timer.seen && shell.banner.out());
}

#[test]
fn over_a_fullscreen_window_it_shows_and_leaves_nothing() {
    let mut shell = shell();
    shell.stands_aside = true;
    start(&mut shell, MINUTE);
    pass(&mut shell, 0);
    assert!(shell.away());
    pass(&mut shell, MINUTE);
    assert!(!shell.away() && shell.banner.out() && shell.orb_whole());
    assert_eq!(shell.frame.as_ref().map(|frame| frame.rect), shell.orb_rect().map(|rect| rect.to_f32()), "the orb is in its corner");
    shell.close_timer();
    assert!(!shell.away(), "it fades first");
    pass(&mut shell, 0);
    assert!(shell.away() && !shell.banner.out());
}

#[test]
fn a_notification_that_waits_for_fullscreen_to_end_doesnt_keep_it_there() {
    let mut shell = shell();
    shell.stands_aside = true;
    shell.banner.arrival = Some((crate::sample::Alert::default(), 0.0));
    start(&mut shell, MINUTE);
    pass(&mut shell, MINUTE);
    assert!(shell.banner_shows_timer());
    shell.close_timer();
    (0..3).for_each(|_| pass(&mut shell, 0));
    assert!(shell.away() && shell.banner.arrival.is_some(), "and it is still to come");
}

#[test]
fn a_click_on_the_orb_over_a_fullscreen_window_only_closes_it() {
    let mut shell = shell();
    shell.stands_aside = true;
    start(&mut shell, MINUTE);
    (0..3).for_each(|_| pass(&mut shell, MINUTE));
    let orb = shell.orb_rect().unwrap();
    assert!(shell.orb_press(crate::geom::Point { x: (orb.x + orb.w / 2) as f64, y: (orb.y + orb.h / 2) as f64 }));
    shell.orb_release();
    assert!(shell.timer_over().is_none() && !shell.orb_expanded());
}

#[test]
fn it_can_be_told_to_wait_for_fullscreen_and_focus_to_end() {
    let mut shell = shell();
    shell.theme.timer_interrupts = false;
    (shell.stands_aside, shell.agent.focus) = (true, true);
    start(&mut shell, MINUTE);
    pass(&mut shell, MINUTE);
    assert!(shell.away() && shell.timer_over().is_none());
    shell.open_drawer(None);
    shell.close_drawer();
    shell.stands_aside = false;
    pass(&mut shell, 0);
    assert_eq!(shell.timer_over(), None);
    shell.agent.focus = false;
    pass(&mut shell, 0);
    assert!(shell.timer_over().is_some() && shell.banner.out(), "opening the drawer didn't close what nobody saw");
}

#[test]
fn a_notification_goes_first_and_it_comes_back() {
    let mut shell = shell();
    start(&mut shell, MINUTE);
    pass(&mut shell, MINUTE);
    shell.banner.arrival = Some((crate::sample::Alert::default(), 0.0));
    let _ = shell.tick_orb(16.0);
    assert!(!shell.banner_shows_timer());
    (0..300).for_each(|_| { let _ = shell.tick_orb(16.0); });
    assert!(shell.banner.arrival.is_none() && shell.banner_shows_timer());
}

#[test]
fn a_new_one_replaces_it_and_it_can_be_stopped() {
    let mut shell = shell();
    start(&mut shell, MINUTE);
    pass(&mut shell, 30 * SECOND);
    assert_eq!(shell.timer.says(&TimerRow::Stop)[1], "30 seconds left");
    start(&mut shell, 10 * MINUTE);
    assert_eq!(shell.timer.left().unwrap().0, 10 * MINUTE);
    shell.pick_timer(TimerRow::Stop);
    pass(&mut shell, HOUR);
    assert!(!shell.timer.is_running() && shell.timer_over().is_none());
}

#[test]
fn a_report_has_no_name() {
    let mut shell = shell();
    shell.pick_timer(TimerRow::Start { ms: MINUTE, name: "secret".into() });
    assert!(!shell.orb_report().to_string().contains("secret"));
    pass(&mut shell, MINUTE);
    assert!(!shell.orb_report().to_string().contains("secret"));
}
