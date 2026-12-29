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

fn familiar() -> Familiar {
    let mut config = spatil_config::SpatilConfig::default();
    config.animation.enabled = false;
    let mut familiar = Familiar::new(&config);
    familiar.zone = ZONE;
    familiar.pointer = crate::geom::Point { x: 960.0, y: 500.0 };
    familiar.timer.now = 5_000_000;
    familiar
}

fn pass(familiar: &mut Familiar, ms: u64) {
    familiar.timer.now += ms;
    (0..60).for_each(|_| familiar.tick_orb(16.0));
}

fn start(familiar: &mut Familiar, ms: u64) {
    familiar.pick_timer(TimerRow::Start { ms, name: String::new() });
}

#[test]
fn the_line_is_as_long_as_what_is_left() {
    let mut familiar = familiar();
    familiar.theme.fades = false;
    assert_eq!(familiar.timer_line(), None);
    start(&mut familiar, 10 * MINUTE);
    let whole = familiar.timer_line().unwrap();
    assert!((whole.len - whole.round.length()).abs() < 1.0 && whole.width == 3.0);
    pass(&mut familiar, 9 * MINUTE);
    let tenth = familiar.timer_line().unwrap();
    assert!((tenth.len - whole.len / 10.0).abs() < 1.0);
    let middle = |line: &GapLine| line.from + line.len * 0.5;
    assert!((middle(&tenth) - middle(&whole)).abs() < 1e-2, "it ends at the orb's corner");
}

#[test]
fn with_less_motion_the_line_goes_in_steps() {
    let mut familiar = familiar();
    start(&mut familiar, 12 * MINUTE);
    let whole = familiar.timer_line().unwrap().len;
    pass(&mut familiar, MINUTE - 1);
    assert_eq!(familiar.timer_line().unwrap().len, whole);
    pass(&mut familiar, 2);
    assert!((familiar.timer_line().unwrap().len - whole * 11.0 / 12.0).abs() < 0.1);
}

#[test]
fn the_line_stands_aside_with_the_orb_and_can_be_off() {
    let mut familiar = familiar();
    start(&mut familiar, MINUTE);
    for hide in [|f: &mut Familiar| f.stands_aside = true, |f: &mut Familiar| f.locked = true, |f: &mut Familiar| f.theme.timer_line = false] {
        hide(&mut familiar);
        assert_eq!(familiar.timer_line(), None);
        (familiar.stands_aside, familiar.locked, familiar.theme.timer_line) = (false, false, true);
    }
    assert!(familiar.timer_line().is_some());
}

#[test]
fn time_is_up_stays_until_it_is_closed() {
    let mut familiar = familiar();
    start(&mut familiar, MINUTE);
    pass(&mut familiar, MINUTE - 1);
    assert!(!familiar.banner.out() && familiar.timer.is_running());
    pass(&mut familiar, 1);
    assert_eq!(familiar.timer_over(), Some("Your 1 minute timer"));
    pass(&mut familiar, 24 * HOUR);
    assert!(familiar.press_banner());
    pass(&mut familiar, 0);
    assert!(familiar.timer_over().is_none() && !familiar.banner.out());
}

#[test]
fn the_drawer_or_the_card_closes_it_once_it_was_seen() {
    for open in [|f: &mut Familiar| f.open_drawer(None), |f: &mut Familiar| f.open_orb()] {
        let mut familiar = familiar();
        start(&mut familiar, MINUTE);
        pass(&mut familiar, MINUTE);
        open(&mut familiar);
        assert_eq!(familiar.timer_over(), None);
    }
    let mut familiar = familiar();
    start(&mut familiar, MINUTE);
    familiar.open_drawer(None);
    pass(&mut familiar, MINUTE);
    assert!(!familiar.timer.seen, "it is behind the open drawer");
    familiar.close_drawer();
    pass(&mut familiar, 0);
    assert!(familiar.timer.seen && familiar.banner.out());
}

#[test]
fn over_a_fullscreen_window_it_shows_and_leaves_nothing() {
    let mut familiar = familiar();
    familiar.stands_aside = true;
    start(&mut familiar, MINUTE);
    pass(&mut familiar, 0);
    assert!(familiar.away());
    pass(&mut familiar, MINUTE);
    assert!(!familiar.away() && familiar.banner.out() && familiar.orb_whole());
    assert_eq!(familiar.frame.as_ref().map(|frame| frame.rect), familiar.orb_rect().map(|rect| rect.to_f32()), "the orb is in its corner");
    familiar.close_timer();
    assert!(!familiar.away(), "it fades first");
    pass(&mut familiar, 0);
    assert!(familiar.away() && !familiar.banner.out());
}

#[test]
fn a_notification_that_waits_for_fullscreen_to_end_doesnt_keep_it_there() {
    let mut familiar = familiar();
    familiar.stands_aside = true;
    familiar.banner.arrival = Some((crate::sample::Alert::default(), 0.0));
    start(&mut familiar, MINUTE);
    pass(&mut familiar, MINUTE);
    assert!(familiar.banner_shows_timer());
    familiar.close_timer();
    (0..3).for_each(|_| pass(&mut familiar, 0));
    assert!(familiar.away() && familiar.banner.arrival.is_some(), "and it is still to come");
}

#[test]
fn a_click_on_the_orb_over_a_fullscreen_window_only_closes_it() {
    let mut familiar = familiar();
    familiar.stands_aside = true;
    start(&mut familiar, MINUTE);
    (0..3).for_each(|_| pass(&mut familiar, MINUTE));
    let orb = familiar.orb_rect().unwrap();
    assert!(familiar.orb_press(crate::geom::Point { x: (orb.x + orb.w / 2) as f64, y: (orb.y + orb.h / 2) as f64 }));
    familiar.orb_release();
    assert!(familiar.timer_over().is_none() && !familiar.orb_expanded());
}

#[test]
fn it_can_be_told_to_wait_for_fullscreen_and_focus_to_end() {
    let mut familiar = familiar();
    familiar.theme.timer_interrupts = false;
    (familiar.stands_aside, familiar.agent.focus) = (true, true);
    start(&mut familiar, MINUTE);
    pass(&mut familiar, MINUTE);
    assert!(familiar.away() && familiar.timer_over().is_none());
    familiar.open_drawer(None);
    familiar.close_drawer();
    familiar.stands_aside = false;
    pass(&mut familiar, 0);
    assert_eq!(familiar.timer_over(), None);
    familiar.agent.focus = false;
    pass(&mut familiar, 0);
    assert!(familiar.timer_over().is_some() && familiar.banner.out(), "opening the drawer didn't close what nobody saw");
}

#[test]
fn a_notification_goes_first_and_it_comes_back() {
    let mut familiar = familiar();
    start(&mut familiar, MINUTE);
    pass(&mut familiar, MINUTE);
    familiar.banner.arrival = Some((crate::sample::Alert::default(), 0.0));
    familiar.tick_orb(16.0);
    assert!(!familiar.banner_shows_timer());
    (0..300).for_each(|_| familiar.tick_orb(16.0));
    assert!(familiar.banner.arrival.is_none() && familiar.banner_shows_timer());
}

#[test]
fn a_new_one_replaces_it_and_it_can_be_stopped() {
    let mut familiar = familiar();
    start(&mut familiar, MINUTE);
    pass(&mut familiar, 30 * SECOND);
    assert_eq!(familiar.timer.says(&TimerRow::Stop)[1], "30 seconds left");
    start(&mut familiar, 10 * MINUTE);
    assert_eq!(familiar.timer.left().unwrap().0, 10 * MINUTE);
    familiar.pick_timer(TimerRow::Stop);
    pass(&mut familiar, HOUR);
    assert!(!familiar.timer.is_running() && familiar.timer_over().is_none());
}

#[test]
fn a_report_has_no_name() {
    let mut familiar = familiar();
    familiar.pick_timer(TimerRow::Start { ms: MINUTE, name: "secret".into() });
    assert!(!familiar.orb_report().to_string().contains("secret"));
    pass(&mut familiar, MINUTE);
    assert!(!familiar.orb_report().to_string().contains("secret"));
}
