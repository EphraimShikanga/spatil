//! Pictures of choosing what to capture, over pictures of a session.

use std::path::Path;
use std::time::Duration;

use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;
use spatil_config::{Corner, SpatilConfig, parse_hex_color};
use spatil_shell::card::Panel;
use spatil_shell::choosing::{draw_area, draw_keys};
use spatil_shell::picker::{Hit, Offer, Picker};
use spatil_shell::sample::{CaptureTarget, Source};
use spatil_hud::canvas::Canvas;
use spatil_hud::render::snapshot::Snapshotter;

use super::drawer::{SIZE, backdrop};
use super::snapshot::{FRAME_MS, MOCKUP_TIME, capture_frame, headless, headless_output};
use crate::capture::choosing::{AREA_KEYS, POINT_KEYS};
use crate::state::SpatilState;

const SCREEN: [f32; 4] = [0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32];
const WINDOWS: [(&str, &str, &str); 5] = [
    ("landing.rs, spatil", "Zed", "editor"),
    ("Why houses face the street", "Zen Browser", "page"),
    ("cargo test", "kitty", "terminal"),
    ("Sunset over the hills", "mpv", "film"),
    ("Notes for the meeting with a long title", "Text Editor", "page"),
];
const AREA: [f32; 4] = [610.0, 300.0, 720.0, 405.0];

/// `behind` holds `<name>.bgra` pictures of a session, each `SIZE`, and `thumb-<name>.bgra`.
pub fn run(out_dir: &Path, behind: &Path) {
    if let Err(err) = pictures(out_dir, behind) {
        eprintln!("hud-snapshot capture: {err}");
    }
}

fn pictures(out_dir: &Path, behind: &Path) -> Result<(), String> {
    let mut config = SpatilConfig::load();
    config.output = vec![spatil_config::OutputEntry { connector: "nested".into(), scale: 1.0, ..Default::default() }];
    spatil_hud::text::warm_fonts(|| {});
    while !spatil_hud::text::fonts_ready() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let larger = config.seeing.size;
    let (screen, area) = (SCREEN.map(|v| v / larger), AREA.map(|v| v / larger));
    let (font, accent, dim) =
        (config.shell.font.clone(), parse_hex_color(&config.shell.accent), config.input.choice_dim);
    let gpu = headless(&config, SIZE.0, SIZE.1)?;
    let shooter = Snapshotter::new(&gpu.device, out_dir, SIZE.0, SIZE.1)?;
    let mut event_loop = EventLoop::<'static, SpatilState>::try_new().map_err(|e| e.to_string())?;
    let display = Display::<SpatilState>::new().map_err(|e| e.to_string())?;
    let mut state = SpatilState::new(display.handle(), event_loop.handle(), event_loop.get_signal(), gpu, config);
    headless_output(&mut state, SIZE);
    std::mem::forget(display);
    state.shell.freeze_orb_clock(MOCKUP_TIME);
    state.shell.sources.capture = Source::Live;
    state.rearrange_layers();
    state.shell.preview_orb_corner(Corner::BottomRight);

    let mut offers: Vec<Offer> = Vec::new();
    let named = WINDOWS.iter().map(|(name, about, picture)| (*name, *about, *picture, false));
    let screens = [("eDP-1", "This screen · 1920 × 1080", "strata-world", true), ("HP E243m", "1920 × 1080", "focused-screen", true)];
    for (i, (name, about, picture, screen)) in named.chain(screens).enumerate() {
        // `w`, `h`, then the pixels.
        let bytes = std::fs::read(behind.join(format!("thumb-{picture}.bgra"))).map_err(|e| format!("{picture}: {e}"))?;
        let side = |at: usize| u32::from_le_bytes(std::array::from_fn(|k| bytes[at + k]));
        let (size, key) = ((side(0), side(4)), format!("offer-{i}"));
        state.wgpu_state.hud.upload_tray_icon(key.clone(), size.0, size.1, &bytes[8..]);
        offers.push(Offer { name: name.into(), about: about.into(), picture: Some((key, size)), screen });
    }

    let picker = |chosen: Option<usize>, again: bool| {
        let mut picker = Picker::new(if again { offers[5..6].to_vec() } else { offers.clone() }, again, true);
        if let Some(chosen) = chosen {
            picker.choose(chosen, screen);
        }
        picker
    };
    let mut settle = |state: &mut SpatilState, ms: f32| {
        let _ = event_loop.dispatch(Some(Duration::ZERO), state);
        for _ in 0..(ms / FRAME_MS) as usize {
            state.last_input = std::time::Instant::now();
            state.shell_facts();
            state.shell.sources.capture = Source::Live;
            state.shell.pointer = spatil_shell::geom::Point::new(200.0, 1000.0);
            let _ = state.shell.tick_orb(FRAME_MS);
        }
    };
    let shoot = |state: &mut SpatilState, name: &str| match capture_frame(&shooter, state, name) {
        Ok(path) => println!("{}", path.display()),
        Err(err) => eprintln!("hud-snapshot {name}: {err}"),
    };
    let mut over = |state: &mut SpatilState, name: &str, scene: &str, draw: &dyn Fn(&mut Canvas)| {
        backdrop(state, Some(behind), scene);
        settle(state, 40.0);
        state.show_shell();
        let mut canvas = Canvas::new(&font, false);
        draw(&mut canvas);
        state.shell.commit_canvas(&mut state.wgpu_state.hud, canvas);
        shoot(state, name);
    };
    let pixels = (AREA[2] as u32, AREA[3] as u32);
    for mode in ["strata", "aether"] {
        over(&mut state, &format!("{mode}-area"), &format!("{mode}-world"), &|c| {
            draw_area(c, screen, area, pixels, dim, accent);
            draw_keys(c, screen, "An area", AREA_KEYS, Some(area));
        });
        for (name, what) in [("window", "A window"), ("workspace", "A workspace")] {
            over(&mut state, &format!("{mode}-{name}"), &format!("{mode}-choosing-{name}"), &|c| {
                draw_keys(c, screen, what, POINT_KEYS, None)
            });
        }
        over(&mut state, &format!("{mode}-picker"), &format!("{mode}-world"), &|c| picker(Some(1), false).draw(c, screen, dim, None, None));
    }
    over(&mut state, "area-on-white", "focused", &|c| {
        draw_area(c, screen, [420.0, 120.0, 900.0, 960.0].map(|v| v / larger), (900, 960), dim, accent);
    });
    over(&mut state, "picker-screen", "focused", &|c| picker(Some(5), false).draw(c, screen, dim, None, None));
    over(&mut state, "picker-first", "focused", &|c| picker(None, false).draw(c, screen, dim, Some(Hit::Offer(3)), None));
    for (name, hit) in [("share", Hit::Share), ("no", Hit::No), ("offer", Hit::Offer(3))] {
        for (held, pressed) in [("pointer", None), ("held", Some(hit))] {
            over(&mut state, &format!("picker-{name}-{held}"), "focused", &|c| picker(Some(5), false).draw(c, screen, dim, Some(hit), pressed));
        }
    }
    over(&mut state, "picker-again", "focused", &|c| picker(Some(0), true).draw(c, screen, dim, None, None));
    for (mode, target) in [("strata", CaptureTarget::Window), ("aether", CaptureTarget::Workspace), ("strata", CaptureTarget::Area), ("aether", CaptureTarget::View)] {
        state.open_card_for_fixture();
        settle(&mut state, 1200.0);
        state.shell.capture.target = target;
        state.shell_do(|f| f.card_push(Panel::Capture));
        settle(&mut state, 1500.0);
        backdrop(&mut state, Some(behind), &format!("{mode}-world"));
        state.show_shell();
        shoot(&mut state, &format!("{mode}-panel-{target:?}").to_lowercase());
        state.reset_for_fixture();
    }
    Ok(())
}
