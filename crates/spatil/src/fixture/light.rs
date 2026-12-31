//! Pictures of the light that says something is being shared, over pictures of a session.

use std::path::Path;
use std::time::Duration;

use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;
use spatil_config::{Corner, FocusedOrb, SpatilConfig};
use spatil_familiar::drawer::DrawerKey;
use spatil_familiar::module::ModuleId;
use spatil_familiar::sample::PrivacyRow;
use spatil_familiar::system::NowPlaying;
use spatil_hud::render::snapshot::Snapshotter;

use super::drawer::{SIZE, backdrop};
use super::snapshot::{FRAME_MS, MOCKUP_TIME, capture_frame, headless, headless_output};
use crate::state::SpatilState;

const MINUTE: u64 = 60_000;

/// `behind` holds `<name>.bgra` pictures of a session, each `SIZE`.
pub fn run(out_dir: &Path, behind: &Path) {
    if let Err(err) = pictures(out_dir, behind) {
        eprintln!("hud-snapshot light: {err}");
    }
}

struct Shot {
    scene: &'static str,
    corner: Corner,
    focused: FocusedOrb,
    timer: bool,
    alerts: u32,
    held: bool,
    trouble: bool,
    kept_by: &'static [&'static str],
    /// Who sees or hears you.
    rows: &'static [(&'static str, &'static str, &'static str)],
    card: bool,
    label: bool,
    music: bool,
}

const SCREEN: (&str, &str, &str) = ("Google Chrome", "sees your screen", "privacy-screen");
const HEARS: (&str, &str, &str) = ("Google Chrome", "hears you", "privacy-mic");
const SEES: (&str, &str, &str) = ("Google Chrome", "sees you", "privacy-camera");

fn pictures(out_dir: &Path, behind: &Path) -> Result<(), String> {
    let mut config = SpatilConfig::load();
    config.output = vec![spatil_config::OutputEntry { connector: "nested".into(), scale: 1.0, ..Default::default() }];
    spatil_hud::text::warm_fonts(|| {});
    while !spatil_hud::text::fonts_ready() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let gpu = headless(&config, SIZE.0, SIZE.1)?;
    let shooter = Snapshotter::new(&gpu.device, out_dir, SIZE.0, SIZE.1)?;
    let mut event_loop = EventLoop::<'static, SpatilState>::try_new().map_err(|e| e.to_string())?;
    let display = Display::<SpatilState>::new().map_err(|e| e.to_string())?;
    let mut state = SpatilState::new(display.handle(), event_loop.handle(), event_loop.get_signal(), gpu, config);
    headless_output(&mut state, SIZE);
    std::mem::forget(display);
    state.familiar.freeze_orb_clock(MOCKUP_TIME);
    state.rearrange_layers();

    let mut clock = 1.0e6;
    let mut shoot = |name: &str, shot: Shot| {
        let _ = event_loop.dispatch(Some(Duration::ZERO), &mut state);
        state.reset_for_fixture();
        state.prepare_fixture();
        backdrop(&mut state, Some(behind), shot.scene);
        let f = &mut state.familiar;
        f.preview_orb_corner(shot.corner);
        f.params.focused = shot.focused;
        (f.agent.alerts, f.agent.focus) = (shot.alerts, shot.held);
        f.agent.privacy = !shot.rows.is_empty();
        let row = |&(app, does, icon): &(&str, &'static str, &'static str)| PrivacyRow { does, app: app.into(), icon, stoppable: does != "sees you", silenced: false };
        f.demo.privacy = shot.rows.iter().map(row).collect();
        f.trouble = if shot.trouble { vec!["Battery low: 9%".into()] } else { Vec::new() };
        f.card.keep_awake = false;
        f.timer = Default::default();
        if shot.timer {
            f.open_drawer(None);
            f.drawer_text("timer 10");
            f.drawer_key(DrawerKey::Enter);
        }
        if shot.card {
            state.open_card_for_fixture();
        }
        let mut left = 2500.0;
        while left > 0.01 {
            state.last_input = std::time::Instant::now();
            state.familiar_facts();
            let f = &mut state.familiar;
            f.timer.now = if shot.timer { 6 * MINUTE } else { 0 };
            f.pointer = spatil_familiar::geom::Point::new(960.0, 540.0);
            f.focused = shot.scene.starts_with("focused") && !shot.label;
            f.stands_aside = shot.scene.starts_with("fullscreen");
            f.kept_by = shot.kept_by.iter().map(|app| app.to_string()).collect();
            f.system.now_playing = shot.music.then(|| NowPlaying { title: "Evening mix".into(), artist: "Someone".into(), playing: true, progress: 0.3 });
            clock += FRAME_MS as f64;
            f.now_ms = clock;
            f.tick_orb(FRAME_MS);
            f.set_hovered_module(shot.label.then_some(ModuleId::Orb));
            f.tick_tooltip(FRAME_MS);
            left -= FRAME_MS;
        }
        state.draw_familiar_for_fixture();
        state.familiar.publish_hud_text(&mut state.wgpu_state.hud);
        match capture_frame(&shooter, &mut state, name) {
            Ok(path) => println!("{}", path.display()),
            Err(err) => eprintln!("hud-snapshot {name}: {err}"),
        }
    };

    let base = |scene| Shot {
        scene,
        corner: Corner::BottomRight,
        focused: FocusedOrb::Rim,
        timer: false,
        alerts: 0,
        held: false,
        trouble: false,
        kept_by: &[],
        rows: &[SCREEN],
        card: false,
        label: false,
        music: false,
    };
    shoot("whole", Shot { alerts: 2, ..base("strata-world") });
    shoot("rim", base("focused"));
    shoot("rim-timer", Shot { timer: true, ..base("focused") });
    shoot("clock", Shot { focused: FocusedOrb::Clock, ..base("focused-clock") });
    shoot("clock-timer", Shot { focused: FocusedOrb::Clock, timer: true, ..base("focused-clock") });
    shoot("fullscreen-film", base("fullscreen"));
    shoot("fullscreen-white", base("fullscreen-white"));

    let full = |scene| Shot {
        rows: &[SCREEN, HEARS, SEES],
        trouble: true,
        timer: true,
        alerts: 3,
        kept_by: &["Google Chrome"],
        ..base(scene)
    };
    for mode in ["strata", "aether"] {
        let scene = if mode == "strata" { "strata-world" } else { "aether-world" };
        shoot(&format!("card-{mode}"), Shot { card: true, trouble: false, ..full(scene) });
        shoot(&format!("label-one-{mode}"), Shot { label: true, rows: &[HEARS], ..base(scene) });
        shoot(&format!("label-several-{mode}"), Shot { label: true, rows: &[SCREEN, HEARS], alerts: 3, timer: true, ..base(scene) });
        shoot(&format!("label-all-{mode}"), Shot { label: true, ..full(scene) });
    }
    for (corner, at) in [
        (Corner::TopLeft, "top-left"),
        (Corner::TopRight, "top-right"),
        (Corner::BottomLeft, "bottom-left"),
        (Corner::BottomRight, "bottom-right"),
    ] {
        shoot(&format!("label-at-{at}"), Shot { label: true, corner, rows: &[SCREEN, HEARS], alerts: 3, timer: true, ..base("focused") });
    }
    shoot("label-focus", Shot { label: true, held: true, alerts: 3, rows: &[HEARS], ..base("strata-world") });
    shoot("label-music", Shot { label: true, music: true, rows: &[], kept_by: &["mpv"], ..base("strata-world") });
    shoot("label-long", Shot { label: true, rows: &[("An App With A Very Long Name Indeed", "sees your screen", "privacy-screen")], ..base("strata-world") });
    Ok(())
}
