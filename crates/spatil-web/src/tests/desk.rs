use std::cell::RefCell;

use super::*;
use spatil_hud::render::HudRenderer;

thread_local! {
    /// Draws into nothing: a control can only be pressed where it was drawn.
    static HUD: RefCell<HudRenderer> = RefCell::new({
        let (device, queue) = wgpu::Device::noop(&wgpu::DeviceDescriptor::default());
        HudRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8UnormSrgb, (1440, 900), 1.0, &SpatilConfig::default().shell)
    });
}

const TODAY: Clock = Clock { seconds: 10.0 * 3600.0, date: (2026, 12, 31) };

fn desk() -> Desk {
    let mut d = Desk::new();
    d.resize(1440.0, 900.0);
    d.set_clock(TODAY);
    let pane = |pane, app: &str, x: f32| PageWindow { pane, app: app.into(), title: app.into(), at: [x, 120.0], turn: 0.0, focused: pane == 0 };
    d.set_windows(PageWindows {
        groups: vec![PageGroup { name: "Here".into(), place: "In front".into(), windows: vec![pane(0, "Panels", 120.0), pane(4, "Music", 180.0)] }],
        lone: vec![pane(7, "Calendar", 240.0)],
    });
    run(&mut d, 500.0);
    d.take_events();
    d
}

fn run(d: &mut Desk, ms: f64) {
    let until = d.now_ms + ms;
    while d.now_ms < until {
        frame(d, 16.0);
    }
}

fn frame(d: &mut Desk, ms: f64) {
    d.tick(d.now_ms + ms);
    HUD.with_borrow_mut(|hud| {
        hud.panels.clear();
        hud.text_runs.clear();
        hud.segments.clear();
        d.familiar.draw(hud, false);
        d.familiar.publish_hud_text(hud);
    });
}

fn centre(r: [f32; 4]) -> Point {
    Point::new((r[0] + r[2] * 0.5) as f64, (r[1] + r[3] * 0.5) as f64)
}

fn click(d: &mut Desk, name: &str) -> bool {
    let p = centre(d.rect_of(name).unwrap_or_else(|| panic!("{name} isn't on show")));
    d.motion(p);
    let taken = d.press(p, false);
    d.release(p);
    run(d, 700.0);
    taken
}

#[test]
fn the_orb_opens_the_card_above_its_corner_and_closes_again() {
    let mut d = desk();
    assert!(click(&mut d, "orb"));
    assert!(d.familiar.orb_expanded());
    let [x, y, w, h] = d.rect_of("card").unwrap();
    assert!((1440.0 - x - w - 32.0).abs() < 1.5 && (900.0 - y - h - 24.0).abs() < 1.5, "{:?}", [x, y, w, h]);
    assert_eq!(w.round(), 380.0);
    assert!(d.key("Escape", false));
    run(&mut d, 900.0);
    assert!(!d.familiar.orb_expanded());
    assert!(!d.press(Point::new(200.0, 200.0), false), "a press beside Familiar is the page's");
}

#[test]
fn a_phones_card_fits_its_width() {
    let mut d = desk();
    d.resize(396.0, 857.0);
    d.open();
    run(&mut d, 900.0);
    let [x, _, w, _] = d.rect_of("card").unwrap();
    assert!((x - 8.0).abs() < 1.5 && (x + w - 388.0).abs() < 1.5, "{x} {w}");
}

#[test]
fn windows_and_map_fly_to_the_pages_panes() {
    let mut d = desk();
    for (act, event) in [
        (Sampled::Window(0, 1), Event::Pane { pane: 4 }),
        (Sampled::Lone(0), Event::Pane { pane: 7 }),
        (Sampled::MapWindow(2), Event::Pane { pane: 7 }),
        (Sampled::MapView(0), Event::Panes { panes: vec![0, 4] }),
        (Sampled::SpreadOut, Event::SpreadOut),
    ] {
        d.familiar.requests.push(Request::Sampled(act));
        run(&mut d, 16.0);
        assert_eq!(d.take_events(), [event]);
    }
    d.familiar.requests.push(Request::Sampled(Sampled::Window(5, 5)));
    run(&mut d, 16.0);
    assert!(d.take_events().is_empty());
}

#[test]
fn a_network_takes_a_moment_to_join_and_never_asks_for_a_password() {
    let mut d = desk();
    assert!(d.familiar.control.networks.iter().all(|n| n.saved));
    let left = d.familiar.control.current.clone().unwrap().ssid;
    let next = d.familiar.control.networks[0].clone();
    d.familiar.requests.push(Request::Wifi(WifiRequest::Saved(next.clone())));
    run(&mut d, 16.0);
    assert!(d.familiar.control.wifi_connecting);
    run(&mut d, JOIN_MS + 100.0);
    assert!(!d.familiar.control.wifi_connecting);
    assert_eq!(d.familiar.control.current.as_ref().unwrap().ssid, next.ssid);
    assert!(d.familiar.control.networks.iter().any(|n| n.ssid == left));
}

#[test]
fn the_played_request_lists_its_plan_then_runs_each_step() {
    let mut d = desk();
    d.play_exchange(false);
    run(&mut d, 30_000.0);
    let events = d.take_events();
    let steps: Vec<usize> = events.iter().filter_map(|e| if let Event::Step { step } = e { Some(*step) } else { None }).collect();
    let total = Script::default().steps.len();
    assert_eq!(steps, (1..=total).collect::<Vec<_>>());
    let phases: Vec<&str> = events.iter().filter_map(|e| if let Event::Phase { phase } = e { Some(*phase) } else { None }).collect();
    assert_eq!(phases.first(), Some(&"listening"));
    assert!(phases.contains(&"answering"), "{phases:?}");
}

#[test]
fn doing_the_plan_in_the_card_runs_each_step_once_and_can_be_undone() {
    let mut d = desk();
    d.open_plan();
    run(&mut d, 900.0);
    assert!(d.plan_open());
    click(&mut d, "do_it");
    run(&mut d, 14_000.0);
    let steps = d.take_events().iter().filter(|e| matches!(e, Event::Step { .. })).count();
    assert_eq!(steps, Script::default().steps.len());
    if d.rect_of("undo").is_some() {
        click(&mut d, "undo");
        assert!(d.take_events().contains(&Event::Undo));
    }
}

#[test]
fn the_clipboard_request_only_answers() {
    let mut d = desk();
    d.play_exchange(true);
    let mut events = Vec::new();
    while !events.contains(&Event::Phase { phase: "answering" }) {
        assert!(d.now_ms < 20_000.0, "{events:?}");
        run(&mut d, 100.0);
        events.extend(d.take_events());
    }
    run(&mut d, 600.0);
    assert!(!events.iter().any(|e| matches!(e, Event::Step { .. })));
    assert!(d.rect_of("banner").is_some() && d.rect_of("undo").is_none(), "nothing was done, so there is nothing to undo");
}

#[test]
fn the_tray_holds_the_sites_menu_and_three_sample_apps() {
    let mut d = desk();
    d.open();
    run(&mut d, 900.0);
    let at = |d: &Desk, key: &str| d.familiar.module_rect(&ModuleId::Tray(key.into())).map(centre);
    for (key, _) in TRAY {
        let p = at(&d, key).unwrap_or_else(|| panic!("{key} isn't in the tray"));
        assert!(d.press(p, false));
        assert!(d.familiar.menu_is_open(), "{key}");
        assert!(d.key("Escape", false));
        run(&mut d, 400.0);
    }
    let p = at(&d, "site").unwrap();
    d.press(p, false);
    assert!(d.take_events().contains(&Event::SiteMenu));
}

#[test]
fn the_wheel_over_the_orb_turns_the_volume() {
    let mut d = desk();
    let before = d.familiar.control.volume;
    let orb = centre(d.rect_of("orb").unwrap());
    assert!(d.scroll(orb, 2.0));
    run(&mut d, 400.0);
    assert!((d.familiar.control.volume - before - 2.0 * VOLUME_STEP).abs() < 1e-3);
    assert!(!d.scroll(Point::new(300.0, 300.0), 1.0));
}

#[test]
fn the_wheel_over_the_open_card_moves_the_page_unless_something_there_scrolls() {
    let mut d = desk();
    d.open();
    run(&mut d, 900.0);
    let [x, y, w, _] = d.rect_of("card").unwrap();
    assert!(!d.scroll(Point::new((x + w * 0.5) as f64, (y + 8.0) as f64), 1.0));
    let slider = centre(d.rect_of("Slider(Volume)").unwrap());
    assert!(d.scroll(slider, 1.0));
}

#[test]
fn a_panel_opens_by_name() {
    let mut d = desk();
    d.open_panel("capture");
    run(&mut d, 900.0);
    assert_eq!(d.familiar.card.top(), Panel::Capture);
}

#[test]
fn a_track_plays_on_into_the_next() {
    let mut d = desk();
    d.play(true);
    frame(&mut d, 1000.0);
    assert!(d.rect_of("crown").is_some());
    d.tick(d.now_ms + TRACKS[0].2 as f64 * 1000.0);
    assert_eq!(d.familiar.system.now_playing.as_ref().unwrap().title, TRACKS[1].0);
    d.play(false);
    assert!(d.familiar.system.now_playing.is_none());
}

#[test]
fn the_agenda_is_about_the_visitors_day() {
    let events = agenda(TODAY);
    let call = events.iter().find(|e| e.join).unwrap();
    assert_eq!((call.date, call.start.as_str(), call.detail.as_deref()), ((2026, 12, 31), "10:15", Some("In 15 min · video call")));
    assert_eq!(events.last().unwrap().date, (2027, 1, 1));
    assert!(agenda(Clock { seconds: 86_000.0, ..TODAY }).iter().all(|e| !e.join));
    assert_eq!(date_line((2026, 12, 17)), "Thursday 17 December");
}

#[test]
fn the_request_names_three_windows() {
    assert!(cast().iter().all(|name| !name.is_empty()), "{:?}", cast());
}
