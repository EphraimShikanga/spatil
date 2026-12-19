use super::*;

fn apps(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn nobody_holding_is_no_text() {
    assert_eq!(kept_awake_text(false, &[]), None);
}

#[test]
fn keep_awake_is_you() {
    assert_eq!(kept_awake_text(true, &[]).as_deref(), Some("Kept awake by you"));
}

#[test]
fn one_app_by_name() {
    assert_eq!(kept_awake_text(false, &apps(&["Firefox"])).as_deref(), Some("Kept awake by Firefox"));
}

#[test]
fn several_are_joined_you_first_each_once() {
    let text = kept_awake_text(true, &apps(&["Firefox", "mpv", "Firefox"]));
    assert_eq!(text.as_deref(), Some("Kept awake by you, Firefox, mpv"));
}

fn countdown(next: IdleNext, left_s: f64) -> IdleCountdown {
    IdleCountdown { next, ends_ms: 1_000.0 + left_s * 1000.0, length_ms: 30_000.0 }
}

#[test]
fn mss_rounds_up_to_whole_seconds() {
    assert_eq!(mss(28.0), "0:28");
    assert_eq!(mss(27.2), "0:28");
    assert_eq!(mss(0.0), "0:00");
    assert_eq!(mss(270.0), "4:30");
    assert_eq!(mss(-3.0), "0:00");
}

#[test]
fn the_dial_is_the_share_of_the_dim_left() {
    let c = countdown(IdleNext::Lock, 12.0);
    assert!((c.level(1_000.0) - 0.4).abs() < 1e-6);
    assert!((c.level(7_000.0) - 0.2).abs() < 1e-6);
    assert_eq!(c.level(60_000.0), 0.0);
    assert_eq!(countdown(IdleNext::Lock, 30.0).level(1_000.0), 1.0);
}

#[test]
fn the_strip_names_what_comes_next() {
    for (next, icon, title) in [
        (IdleNext::Lock, "idle-lock", "Locking soon"),
        (IdleNext::ScreenOff, "idle-screen-off", "Screen off soon"),
        (IdleNext::Sleep, "idle-sleep", "Sleeping soon"),
    ] {
        let content = countdown_content(&countdown(next, 28.0), 1_000.0);
        assert_eq!(content.icon, icon);
        assert_eq!(content.title, title);
        assert_eq!(content.device, "Move to stay");
        assert!(matches!(&content.value, LevelValue::Countdown(t) if t == "0:28"));
        assert!(!content.muted);
    }
}

#[test]
fn the_strip_counts_down_each_second() {
    let c = countdown(IdleNext::ScreenOff, 12.0);
    let at = |now_ms: f64| match countdown_content(&c, now_ms).value {
        LevelValue::Countdown(t) => t,
        _ => String::new(),
    };
    assert_eq!(at(1_000.0), "0:12");
    assert_eq!(at(1_400.0), "0:12");
    assert_eq!(at(2_000.0), "0:11");
    assert_eq!(at(13_000.0), "0:00");
}
