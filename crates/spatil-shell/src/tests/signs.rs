use super::*;
use crate::geom::{Point, Rect};
use crate::module::ModuleId;
use crate::timer::TimerRow;
use spatil_config::SpatilConfig;

const ALL: [Corner; 4] = [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight];

fn shell() -> Shell {
    let mut f = Shell::new(&SpatilConfig::default());
    f.zone = Rect::new(0, 0, 1920, 1080);
    f.pointer = Point::new(900.0, 500.0);
    f
}

fn row(app: &str, does: &'static str) -> PrivacyRow {
    PrivacyRow { does, app: app.into(), icon: "privacy-mic", stoppable: does != "sees you", silenced: false }
}

fn run(f: &mut Shell, ms: f32) {
    for _ in 0..(ms / 16.0) as usize {
        f.now_ms += 16.0;
        let _ = f.tick_orb(16.0);
        let _ = f.tick_tooltip(16.0);
    }
}

fn said(f: &Shell) -> Vec<String> {
    f.signs()
        .iter()
        .map(|sign| match &sign.app {
            Some(app) => format!("{app} {}", sign.text),
            None => sign.text.clone(),
        })
        .collect()
}

fn busy() -> Shell {
    let mut f = shell();
    f.kept_by = vec!["mpv".into()];
    f.pick_timer(TimerRow::Start { ms: 240_000, name: String::new() });
    f.agent.alerts = 3;
    f.trouble = vec!["No network".into()];
    f.system.privacy = vec![row("Google Chrome", "sees your screen"), row("Google Chrome", "hears you")];
    f.agent.privacy_live = true;
    f
}

#[test]
fn nothing_going_on_has_no_signs() {
    assert!(shell().signs().is_empty());
}

#[test]
fn who_sees_and_hears_you_comes_first_then_trouble() {
    let lines = said(&busy());
    assert_eq!(lines[..4], ["Google Chrome sees your screen", "Google Chrome hears you", "No network", "3 new alerts"]);
    assert!(lines[4].starts_with("Timer: ") && lines[5].contains("mpv"), "{lines:?}");
}

#[test]
fn focus_and_alerts_share_their_one_dot_and_one_line() {
    let words = |alerts, held| alerts_text(alerts, held).unwrap_or_default();
    assert_eq!(words(0, false), "");
    assert_eq!(words(1, false), "1 new alert");
    assert_eq!(words(0, true), "Focus is on");
    assert_eq!(words(2, true), "Focus is on, 2 new alerts");
}

#[test]
fn a_long_name_is_cut_and_never_what_it_does() {
    spatil_hud::text::warm_fonts(|| {});
    while !spatil_hud::text::fonts_ready() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let sign = Sign { app: Some("An App With A Very Long Name Indeed".into()), ..Sign::new(Mark::Watched, "sees your screen") };
    let line = sign.line("sans-serif", 12.0, 220.0);
    assert!(line.starts_with("An App") && !line.contains("Indeed") && line.ends_with(" sees your screen"), "{line}");
}

#[test]
fn the_card_leaves_out_what_its_tiles_say() {
    let marks: Vec<Mark> = busy().sign_rows().iter().map(|sign| sign.mark).collect();
    assert_eq!(marks, [Mark::Watched, Mark::Watched, Mark::Timer, Mark::Awake]);
}

#[test]
fn the_label_shows_after_its_time_and_a_line_goes_with_its_sign() {
    let mut f = busy();
    f.theme.label_ms = 1000.0;
    run(&mut f, 500.0);
    f.set_hovered_module(Some(ModuleId::Orb));
    run(&mut f, 900.0);
    assert!(!f.tooltip.visible(), "not before its time");
    run(&mut f, 600.0);
    assert_eq!(f.tooltip.lines().len(), 6);
    f.system.privacy.remove(0);
    f.trouble.clear();
    run(&mut f, 50.0);
    assert_eq!(f.tooltip.lines().len(), 4, "while it is open");
    assert_eq!(f.tooltip.lines()[0].0, Some(Mark::Watched));
    f.open_orb();
    run(&mut f, 800.0);
    assert!(!f.tooltip.visible(), "the control centre has opened over it, and the pointer didn't move");
}

#[test]
fn the_label_comes_once_what_was_in_its_place_is_gone_though_the_pointer_rests() {
    let mut f = busy();
    f.theme.label_ms = 1000.0;
    run(&mut f, 500.0);
    f.open_orb();
    let orb = f.orb_rect().expect("an orb");
    f.pointer_hover(Point::new(f64::from(orb.x + orb.w / 2), f64::from(orb.y + orb.h / 2)));
    run(&mut f, 3000.0);
    assert!(!f.tooltip.visible() && !f.label_waits(), "nothing to wait for while it is open");
    f.close_orb();
    run(&mut f, 800.0);
    assert!(!f.tooltip.visible(), "not at once");
    run(&mut f, 600.0);
    assert!(f.tooltip.visible(), "the pointer never moved");
}

#[test]
fn the_label_is_on_the_screen_and_off_the_orb_in_every_corner() {
    for corner in ALL {
        let mut f = busy();
        f.preview_orb_corner(corner);
        f.set_hovered_module(Some(ModuleId::Orb));
        run(&mut f, 1500.0);
        assert!(f.tooltip.visible());
        let [x, y, w, h] = f.tooltip.rect();
        let [ox, oy, ow, oh] = f.orb_rect().unwrap().to_f32();
        assert!(x >= 0.0 && y >= 0.0 && x + w <= 1920.0 && y + h <= 1080.0, "{corner:?}");
        assert!(x >= ox + ow || x + w <= ox || y >= oy + oh || y + h <= oy, "{corner:?} covers the orb");
    }
}

#[test]
fn the_light_is_wholly_on_the_screen_wherever_it_is() {
    for corner in ALL {
        for (focused, aside) in [(FocusedOrb::Rim, false), (FocusedOrb::Clock, false), (FocusedOrb::Rim, true)] {
            for gap in [2.0, 8.0, 24.0] {
                let mut f = busy();
                f.timer = Default::default();
                (f.params.focused, f.focused, f.stands_aside, f.gap) = (focused, true, aside, gap);
                f.preview_orb_corner(corner);
                run(&mut f, 3000.0);
                let ([x, y], size) = f.light().expect("a light");
                let half = size * 0.5 - 0.01;
                assert!(x - half >= 0.0 && y - half >= 0.0 && x + half <= 1920.0 && y + half <= 1080.0, "{corner:?} {focused:?} {aside} {gap}: {x} {y}");
                assert!((size - LIGHT).abs() < 0.1, "{size}");
            }
        }
    }
}

#[test]
fn nobody_is_said_to_hear_you_while_the_microphone_is_off() {
    let mut f = shell();
    f.system.privacy = vec![PrivacyRow { silenced: true, ..row("Zoom", "hears you") }];
    assert_eq!(said(&f), ["Zoom can't hear you"]);
    let sign = &f.signs()[0];
    assert_eq!(sign.more.as_deref(), Some(MICROPHONE_OFF));
    assert!(sign.mark == Mark::Watched && sign.stops.is_some(), "it still has the microphone, so it stays, with its light");
    let mut f = Shell::new(&SpatilConfig::default());
    (f.sampled, f.agent.privacy) = (true, true);
    f.set_mic_muted(true);
    assert_eq!(said(&f)[..2], ["Discord can't hear you", "Firefox sees your screen"]);
    f.set_mic_muted(false);
    assert_eq!(said(&f)[0], "Discord hears you");
}
