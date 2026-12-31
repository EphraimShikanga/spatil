use super::*;
use crate::sample::control as design_fixture;

#[test]
fn the_overview_is_as_tall_as_the_design() {
    assert_eq!(height(&design_fixture(), 0), 509.0);
    assert_eq!(height(&design_fixture(), 2), 509.0 + 98.0 + 14.0, "two rows, 6 apart");
    let mut bare = design_fixture();
    bare.tray.clear();
    bare.brightness = None;
    assert_eq!(height(&bare, 0), 509.0 - 46.0 - 38.0, "no tray row, one slider row");
}

#[test]
fn sections_sit_where_main_spec_puts_them() {
    let card = [48.0, 299.0, 380.0, 509.0];
    let tops: Vec<f32> = tops(Corner::BottomRight, card, &design_fixture(), 0).iter().map(|(_, y)| y - card[1]).collect();
    assert_eq!(tops, vec![16.0, 62.0, 136.0, 274.0, 353.0, 441.0]);
}

#[test]
fn top_corners_stack_from_the_orb() {
    let card = [12.0, 12.0, 380.0, 509.0];
    let order: Vec<Section> = tops(Corner::TopLeft, card, &design_fixture(), 0).into_iter().map(|(s, _)| s).collect();
    assert_eq!(order.first(), Some(&Section::Foot));
    assert_eq!(order.last(), Some(&Section::Tray));
    assert_eq!(tops(Corner::TopLeft, card, &design_fixture(), 0)[0].1, 24.0, "the foot's orb is the closed orb");
}

#[test]
fn battery_detail_reads_like_the_design() {
    use crate::control::Battery;
    assert_eq!(battery_detail(&Battery { percent: 72, seconds: Some(15000) }), "72% · 4h 10m");
    assert_eq!(battery_detail(&Battery { percent: 72, seconds: None }), "72%");
}

#[test]
fn apps_come_first_and_every_place_is_still_reached() {
    assert_eq!(destinations(true)[0], Target::Apps);
    assert!(!destinations(true).contains(&Target::Destination(Destination::Calendar)), "the date leads there");
    assert_eq!(destinations(false), Destination::ALL.map(Target::Destination));
}

fn sampled() -> Shell {
    let mut f = Shell::new(&spatil_config::SpatilConfig::default());
    (f.sampled, f.control) = (true, design_fixture());
    f.card.hits.push(Target::Slider(Slider::Volume), [92.0, 0.0, 216.0, 34.0]);
    (f.control.volume, f.control.muted) = (0.5, true);
    f
}

/// Presses the slider, whose track is 200 long from 100, at the first place and moves to the others.
fn drag(f: &mut Shell, places: &[f64]) {
    let at = |x: f64| crate::geom::Point::new(x, 17.0);
    f.slider_grab(Slider::Volume, at(places[0]));
    for x in places {
        f.slider_drag(Slider::Volume, at(*x));
    }
}

#[test]
fn turning_the_volume_up_unmutes_and_down_does_not() {
    for (places, muted) in [
        (&[200.0, 160.0, 120.0][..], true),
        (&[206.0, 205.0, 150.0], true),
        (&[200.0, 203.0], true),
        (&[200.0, 203.0, 210.0], false),
        (&[260.0], false),
        (&[200.0, 120.0, 130.0], false),
        (&[120.0], true),
    ] {
        let mut f = sampled();
        drag(&mut f, places);
        assert_eq!(f.control.muted, muted, "{places:?}");
    }
    let mut f = sampled();
    f.slider_scroll(Slider::Volume, -1.0);
    assert!(f.control.muted && (f.control.volume - 0.45).abs() < 1e-5);
    f.slider_scroll(Slider::Volume, 1.0);
    assert!(!f.control.muted);
    f.control = crate::control::ControlData { volume: 1.0, muted: true, ..design_fixture() };
    f.turn_volume(0.05);
    assert!(!f.control.muted, "also when it can't get louder");
}

#[test]
fn another_slider_leaves_the_sound_muted() {
    let mut f = sampled();
    f.card.hits.push(Target::Slider(Slider::Brightness), [92.0, 40.0, 216.0, 34.0]);
    f.slider_grab(Slider::Brightness, crate::geom::Point::new(150.0, 57.0));
    f.slider_drag(Slider::Brightness, crate::geom::Point::new(290.0, 57.0));
    assert!(f.control.muted);
}

#[test]
fn the_speaker_mutes_what_is_heard() {
    let mut f = sampled();
    f.card_activate(Target::Speaker);
    assert!(!f.control.muted && f.control.volume == 0.5);
    f.sampled = false;
    f.requests.clear();
    f.card_activate(Target::Speaker);
    assert_eq!(format!("{:?}", f.requests), "[Muted(true)]", "a real system is asked, and says when it is so");
    assert!(!f.control.muted);
}

#[test]
fn what_the_battery_panel_is_called_follows_the_computer() {
    let mut f = Shell::new(&spatil_config::SpatilConfig::default());
    (f.control, f.sources.battery) = (design_fixture(), Source::Live);
    f.system.power.modes = Some((Some(1), [true; 3]));
    assert_eq!(f.battery_name(), Some("Battery"));
    f.control.battery = None;
    assert_eq!(f.battery_name(), Some("Power mode"), "a desktop computer");
    f.system.power.modes = None;
    assert_eq!(f.battery_name(), None, "nothing to show and no way to it");
}

/// A shell that has been left alone for long enough to have stopped.
fn left_alone(second_hand: &str, idle: bool) -> crate::Next {
    let mut config = spatil_config::SpatilConfig::default();
    config.shell.second_hand = second_hand.into();
    let mut f = Shell::new(&config);
    f.zone = crate::geom::Rect { x: 0, y: 0, w: 1920, h: 1080 };
    f.seconds_of_day = 10.25;
    f.idle_for_ms = if idle { f.params.idle_ms + 1.0 } else { 0.0 };
    let mut next = crate::Next::Now;
    for _ in 0..600 {
        f.now_ms += 16.0;
        next = f.tick_orb(16.0);
    }
    next.map(|at| at - f.now_ms)
}

#[test]
fn a_shell_left_alone_waits_for_its_clock() {
    let crate::Next::At(ms) = left_alone("ticks", true) else { panic!("it never rests") };
    assert!((740.0..800.0).contains(&ms), "the next second is in 750 ms, not {ms}");
    assert_eq!(left_alone("sweeps", true), crate::Next::Now, "a sweeping hand moves all the time");
    let crate::Next::At(ms) = left_alone("sweeps", false) else { panic!("it never rests") };
    assert!(ms > 1000.0, "without a second hand there is nothing to do for {ms} ms");
}
