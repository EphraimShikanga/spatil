use super::*;
use crate::geom::{Point, Rect};
use crate::system::Power;

fn shell() -> Shell {
    let mut shell = Shell::new(&spatil_config::SpatilConfig::default());
    shell.zone = Rect::new(0, 0, 1600, 1000);
    shell.pointer = Point { x: 400.0, y: 400.0 };
    shell.theme.fades = true;
    shell.theme.still = true;
    shell.system.power = Power { modes: Some((Some(1), [true; 3])), ..Power::default() };
    shell
}

fn reads(shell: &mut Shell, percent: u8, supply: Supply) {
    shell.battery_reads(Some(Reading { percent, seconds: Some(1500), supply }));
}

fn drains(shell: &mut Shell, percent: u8) {
    reads(shell, percent, Supply::Draining);
    frames(shell, 40);
}

fn frames(shell: &mut Shell, count: usize) {
    for _ in 0..count {
        shell.now_ms += 16.0;
        let _ = shell.tick_orb(16.0);
    }
}

fn notices(shell: &mut Shell) -> Vec<Option<[String; 2]>> {
    let asked = std::mem::take(&mut shell.requests);
    asked.into_iter().filter_map(|request| if let Request::BatteryNotice(text) = request { Some(text) } else { None }).collect()
}

#[test]
fn each_warning_comes_once_until_the_charger_was_in() {
    let mut shell = shell();
    drains(&mut shell, 16);
    assert_eq!((shell.low_battery(), shell.battery_warns()), (None, None));
    drains(&mut shell, 15);
    assert_eq!(shell.battery_warns(), Some(Low::First));
    shell.press_battery(Low::First, None);
    for percent in [14, 16, 15, 6] {
        drains(&mut shell, percent);
        assert_eq!(shell.battery_warns(), None, "{percent}");
    }
    drains(&mut shell, 5);
    assert_eq!(shell.battery_warns(), Some(Low::Last));
    shell.press_battery(Low::Last, Some(BannerButton::CloseBattery));
    drains(&mut shell, 2);
    assert_eq!((shell.low_battery(), shell.battery_warns()), (Some(Low::Last), None), "the sign stays");
    reads(&mut shell, 2, Supply::Plugged);
    assert_eq!(shell.low_battery(), None);
    drains(&mut shell, 4);
    assert_eq!(shell.battery_warns(), Some(Low::Last));
}

#[test]
fn a_fall_past_both_gives_only_the_last() {
    let mut shell = shell();
    drains(&mut shell, 16);
    drains(&mut shell, 4);
    assert_eq!(shell.battery_warns(), Some(Low::Last));
    shell.press_battery(Low::Last, Some(BannerButton::CloseBattery));
    drains(&mut shell, 4);
    assert_eq!(shell.battery_warns(), None, "and the first doesn't come after it");
}

#[test]
fn the_first_goes_by_itself_and_leaves_a_line_under_alerts() {
    let mut shell = shell();
    drains(&mut shell, 15);
    frames(&mut shell, 9000 / 16);
    assert_eq!(shell.battery_warns(), Some(Low::First));
    frames(&mut shell, 1000 / 16);
    assert_eq!(shell.battery_warns(), None);
    assert_eq!(notices(&mut shell), [Some(["Battery: 15% left".to_string(), "About 25 minutes".to_string()])]);
    reads(&mut shell, 15, Supply::Plugged);
    assert_eq!(notices(&mut shell), [None], "plugged in, that goes too");
}

#[test]
fn the_last_stays_and_only_its_buttons_answer() {
    let mut shell = shell();
    drains(&mut shell, 5);
    frames(&mut shell, 60_000 / 16);
    shell.press_battery(Low::Last, None);
    assert_eq!(shell.battery_warns(), Some(Low::Last));
    shell.press_battery(Low::Last, Some(BannerButton::SavePower));
    assert!(shell.requests.contains(&Request::PowerMode(0)));
    assert_eq!(shell.battery_warns(), Some(Low::Last), "its words still count");
    shell.open_orb();
    assert_eq!(shell.battery_warns(), None, "the control centre closes it, which the keys can open");
}

#[test]
fn a_moment_without_knowing_changes_nothing() {
    let mut shell = shell();
    drains(&mut shell, 5);
    shell.press_battery(Low::Last, Some(BannerButton::CloseBattery));
    reads(&mut shell, 5, Supply::Unsure);
    drains(&mut shell, 5);
    assert_eq!((shell.low_battery(), shell.battery_warns()), (Some(Low::Last), None));
}

#[test]
fn it_waits_for_the_lock_screen_and_shows_over_fullscreen_and_focus() {
    let mut shell = shell();
    shell.locked = true;
    drains(&mut shell, 5);
    assert_eq!(shell.battery_warns(), None);
    (shell.locked, shell.stands_aside, shell.agent.focus) = (false, true, true);
    frames(&mut shell, 40);
    assert!(!shell.away() && shell.banner.out() && shell.orb_whole());
    reads(&mut shell, 5, Supply::Plugged);
    frames(&mut shell, 60);
    assert!(shell.away() && !shell.banner.out());
}

#[test]
fn a_timer_that_ends_meanwhile_keeps_the_orb_there() {
    let mut shell = shell();
    shell.stands_aside = true;
    drains(&mut shell, 15);
    shell.pick_timer(crate::timer::TimerRow::Start { ms: 1000, name: String::new() });
    shell.timer.now = 2000;
    frames(&mut shell, 2);
    shell.press_battery(Low::First, None);
    frames(&mut shell, 1);
    assert!(!shell.away() && shell.orb_whole(), "the timer's turn");
    frames(&mut shell, 1);
    shell.close_timer();
    frames(&mut shell, 60);
    assert!(shell.away());
}

#[test]
fn what_it_says_follows_what_is_known() {
    let mut shell = shell();
    drains(&mut shell, 14);
    assert_eq!(shell.battery_sign().unwrap().text, "Battery low: 14%, about 25 minutes");
    shell.battery_reads(Some(Reading { percent: 14, seconds: None, supply: Supply::Draining }));
    assert_eq!(shell.battery_sign().unwrap().text, "Battery low: 14%");
    assert_eq!(shell.battery_lines_of(Low::First), ["It isn\u{2019}t charging"]);
    assert_eq!(shell.battery_lines_of(Low::Last), ["Save your work or find the charger."]);
    shell.system.power.when_empty = Some(WhenEmpty::TurnsOff);
    assert_eq!(shell.battery_lines_of(Low::Last)[1], "The computer soon turns itself off.");
}

#[test]
fn save_power_is_there_only_when_it_helps() {
    let mut shell = shell();
    assert!(shell.can_save_power());
    for modes in [None, Some((Some(0), [true; 3])), Some((Some(1), [false, true, true]))] {
        shell.system.power.modes = modes;
        assert!(!shell.can_save_power(), "{modes:?}");
    }
    assert_eq!(shell.battery_banner(Low::First)[0], NARROW);
}
