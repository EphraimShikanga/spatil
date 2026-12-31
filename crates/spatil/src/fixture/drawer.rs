//! Pictures of the app drawer on sample apps, over pictures of a session.

use std::path::Path;
use std::time::Duration;

use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;
use smithay::reexports::wayland_server::backend::ObjectId;
use spatil_config::{Corner, SpatilConfig, parse_hex_color};
use spatil_shell::drawer::{DrawerApp, DrawerKey, Shelf, icon_key, icon_size};
use spatil_shell::finds::{DrawerWindow, DrawerWorkspace};
use spatil_shell::sample::Source;
use spatil_hud::render::snapshot::{Snapshotter, write_png};
use spatil_services::tray::icon::icon_fitted;

use super::snapshot::{FRAME_MS, MOCKUP_TIME, capture_frame, headless, headless_output};
use crate::renderer::HudQuad;
use crate::state::SpatilState;
use crate::state::picks::NoX11;
use crate::state::window_back::{Says, waiting_label};

pub(super) const SIZE: (u32, u32) = (1920, 1080);
/// A focused window's size on that screen.
const WINDOW: (u32, u32) = (1904, 1064);

const APPS: &[(&str, &str, &str)] = &[
    ("Ark", "ark", "Archiving Tool"),
    ("btop++", "btop", "System Monitor"),
    ("CMake", "CMakeSetup", "Build Tool"),
    ("DBeaver Community", "dbeaver", "Database Manager"),
    ("Dolphin", "org.kde.dolphin", "File Manager"),
    ("FontForge", "org.fontforge.FontForge", "Font Editor"),
    ("Google Chrome", "google-chrome", "Web Browser"),
    ("KDE Partition Manager", "partitionmanager", "Partition Editor"),
    ("kitty", "kitty", "Terminal"),
    ("Neovim", "nvim", "Text Editor"),
    ("No Icon Here", "an-icon-nobody-has", "Sample"),
    ("OpenJDK Java 25 Console", "java25-openjdk", ""),
    ("OpenJDK Java 25 Shell", "java25-openjdk", ""),
    ("Oracle VirtualBox", "virtualbox", "Virtual Machines"),
    ("Postman", "postman", ""),
    ("PulseAudio Volume Control", "multimedia-volume-control", "Volume Control"),
    ("Qt Linguist", "linguist", ""),
    ("SongRec", "re.fossplant.songrec", ""),
    ("System Settings", "preferences-system", "Settings"),
    ("Thunar File Manager", "org.xfce.thunar", "File Manager"),
    ("Vivaldi", "vivaldi", "Web Browser"),
    ("Zed", "zed", "Text Editor"),
    ("Zen Browser", "zen-browser", "Web Browser"),
];
const PINNED: [&str; 4] = ["Zen Browser", "Dolphin", "Zed", "kitty"];

/// `behind` holds `<name>.bgra` pictures of a session, each `SIZE`.
pub fn run(out_dir: &Path, behind: Option<&Path>) {
    if let Err(err) = pictures(out_dir, behind) {
        eprintln!("hud-snapshot drawer: {err}");
    }
}

fn pictures(out_dir: &Path, behind: Option<&Path>) -> Result<(), String> {
    let mut config = SpatilConfig::load();
    config.output = vec![spatil_config::OutputEntry { connector: "nested".into(), scale: 1.0, ..Default::default() }];
    spatil_hud::text::warm_fonts(|| {});
    while !spatil_hud::text::fonts_ready() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let font = config.shell.font.clone();
    let mut gpu = headless(&config, SIZE.0, SIZE.1)?;
    gpu.flat_backdrop = Some(parse_hex_color("#3A3E46"));
    let shooter = Snapshotter::new(&gpu.device, out_dir, SIZE.0, SIZE.1)?;
    let mut event_loop = EventLoop::<'static, SpatilState>::try_new().map_err(|e| e.to_string())?;
    let display = Display::<SpatilState>::new().map_err(|e| e.to_string())?;
    let mut state = SpatilState::new(display.handle(), event_loop.handle(), event_loop.get_signal(), gpu, config);
    headless_output(&mut state, SIZE);
    std::mem::forget(display);
    state.shell.freeze_orb_clock(MOCKUP_TIME);
    state.rearrange_layers();
    fill(&mut state);

    let clock = std::cell::Cell::new(0);
    let (whole, rim) = (Corner::BottomRight, Corner::TopLeft);
    let mut shoot = |name: &str, scene: &str, corner: Corner, ms: f32, set: &dyn Fn(&mut SpatilState)| {
        let _ = event_loop.dispatch(Some(Duration::ZERO), &mut state);
        backdrop(&mut state, behind, scene);
        state.shell.preview_orb_corner(corner);
        state.shell.close_drawer();
        let play = |state: &mut SpatilState, ms: f32| {
            let mut left = ms;
            while left > 0.01 {
                state.last_input = std::time::Instant::now();
                state.shell_facts();
                state.shell.timer.now = clock.get();
                state.shell.pointer = spatil_shell::geom::Point::new(960.0, 900.0);
                state.shell.focused = scene == "focused";
                state.shell.stands_aside = scene == "fullscreen";
                let _ = state.shell.tick_orb(left.min(FRAME_MS));
                left -= FRAME_MS;
            }
        };
        play(&mut state, 2500.0);
        state.shell.open_drawer(None);
        set(&mut state);
        play(&mut state, ms);
        state.draw_shell_for_fixture();
        match capture_frame(&shooter, &mut state, name) {
            Ok(path) => println!("{}", path.display()),
            Err(err) => eprintln!("hud-snapshot {name}: {err}"),
        }
    };

    const OPEN: f32 = 1000.0;
    let point_at = |name: &'static str| {
        move |state: &mut SpatilState| {
            state.shell.choose_app(name);
        }
    };
    let type_in = |text: &'static str| {
        move |state: &mut SpatilState| {
            state.shell.drawer_text(text);
        }
    };
    shoot("open", "world", whole, OPEN, &point_at("Google Chrome"));
    shoot("open-focused", "focused", rim, OPEN, &|_| {});
    shoot("scrolled", "world", whole, OPEN, &|s| s.shell.drawer_scroll(0.0, 1.0e6));
    for (moment, ms) in [(0, 0.0), (1, 60.0), (2, 125.0), (3, 220.0), (4, 330.0), (5, 440.0)] {
        shoot(&format!("flight-bottom-right-{moment}"), "world", whole, ms, &|_| {});
        shoot(&format!("flight-top-left-{moment}"), "focused", rim, ms, &|_| {});
    }
    shoot("open-fullscreen", "fullscreen", whole, OPEN, &|_| {});
    shoot("search", "world", whole, OPEN, &type_in("ze"));
    shoot("search-more", "world", whole, OPEN, &type_in("man"));
    shoot("search-windows", "world", whole, OPEN, &type_in("ze"));
    shoot("search-workspace", "world", whole, OPEN, &type_in("wri"));
    shoot("search-panel", "world", whole, OPEN, &type_in("so"));
    shoot("search-typo", "world", whole, OPEN, &type_in("doplhin"));
    shoot("timer-how", "world", whole, OPEN, &type_in("tim"));
    shoot("timer-start", "world", whole, OPEN, &type_in("timer 10 tea"));
    shoot("search-nothing", "world", whole, OPEN, &type_in("blender"));

    // Shut again, to show the line and what is said at the end.
    let at = |ms: u64| {
        let clock = &clock;
        move |state: &mut SpatilState| {
            state.shell.timer = Default::default();
            state.shell.drawer_text("timer 10");
            state.shell.drawer_key(DrawerKey::Enter);
            clock.set(ms);
        }
    };
    const MINUTE: u64 = 60_000;
    for (name, ms) in [("start", MINUTE / 2), ("near-the-end", 9 * MINUTE), ("over", 10 * MINUTE)] {
        shoot(&format!("timer-{name}-world"), "world", whole, 2.5 * OPEN, &at(ms));
        shoot(&format!("timer-{name}-focused"), "focused", whole, 2.5 * OPEN, &at(ms));
    }
    shoot("timer-over-fullscreen", "fullscreen", whole, 2.5 * OPEN, &at(10 * MINUTE));

    let needs_x11 = |why| Says::NeedsX11 { why, program: None };
    let panels = [
        ("waiting", Says::Opening),
        ("didnt-open", Says::DidNotOpen),
        ("x11-missing", needs_x11(NoX11::Missing)),
        ("x11-off", needs_x11(NoX11::Off)),
    ];
    for (name, says) in panels {
        panel(&out_dir.join(format!("panel-{name}.png")), says, &font)?;
    }
    Ok(())
}

/// Open windows: the title, the app and the workspace.
const WINDOWS: &[(&str, &str, Option<&str>)] = &[
    ("Why houses face the street", "Zen Browser", Some("Reading")),
    ("landing.rs, spatil", "Zed", Some("Spatil")),
    ("Zenith and nadir, an encyclopedia article with a long title", "Zen Browser", Some("Writing")),
    ("Downloads", "Dolphin", None),
];

fn fill(state: &mut SpatilState) {
    let windows = WINDOWS.iter().enumerate().map(|(i, (title, app, workspace))| DrawerWindow {
        id: i as u32,
        title: title.to_string(),
        app: Some(app.to_string()),
        app_name: app.to_string(),
        workspace: workspace.map(String::from),
        used: Some(i as u64),
    });
    let workspaces = [("Reading", 1), ("Spatil", 3), ("Writing", 1)].into_iter().zip(1..);
    let workspaces = workspaces.map(|((name, windows), number)| DrawerWorkspace { number, name: name.to_string(), windows });
    (state.shell.sources.wifi, state.shell.sources.sound) = (Source::Live, Source::Live);
    state.shell.set_open(windows.collect(), workspaces.collect());
    let app = |(name, _, kind): &(&str, &str, &str)| DrawerApp { id: name.to_string(), name: name.to_string(), kind: kind.to_string(), keywords: Vec::new() };
    state.shell.set_apps(APPS.iter().map(app).collect());
    state.shell.set_pins(PINNED.map(String::from).to_vec());
    for (name, icon, _) in APPS {
        for shelf in [Shelf::Pinned, Shelf::All, Shelf::Found] {
            if let Some(image) = icon_fitted(icon, icon_size(shelf) as u32) {
                state.wgpu_state.hud.upload_tray_icon(icon_key(shelf, name), image.width, image.height, &image.bgra);
            }
        }
    }
}

pub(super) fn backdrop(state: &mut SpatilState, behind: Option<&Path>, scene: &str) {
    state.wgpu_state.hud_layout.clear();
    let Some(bytes) = behind.and_then(|dir| std::fs::read(dir.join(format!("{scene}.bgra"))).ok()) else { return };
    if bytes.len() != (SIZE.0 * SIZE.1 * 4) as usize {
        return eprintln!("hud-snapshot: {scene}.bgra is not {}x{}", SIZE.0, SIZE.1);
    }
    let output = state.outputs.iter().next().map(|s| s.name().to_string()).unwrap_or_default();
    state.wgpu_state.upload_shm_texture(ObjectId::null(), SIZE.0, SIZE.1, SIZE.0 * 4, &bytes, false);
    state.wgpu_state.hud_layout = vec![HudQuad { output, id: ObjectId::null(), rect: [0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32] }];
}

/// The waiting panel at a window's own size.
fn panel(path: &Path, says: Says, font: &str) -> Result<(), String> {
    /// `orb_color`, lifted as a window's back is.
    const PLATE: [u8; 3] = [21, 25, 32];
    let label = waiting_label("Zen Browser", "zen-browser", &says, font, 1.0);
    let (w, h) = WINDOW;
    let mut rgba: Vec<u8> = PLATE.into_iter().chain([255]).cycle().take((w * h * 4) as usize).collect();
    let (left, top) = ((w - label.width) / 2, (h - label.height) / 2);
    for y in 0..label.height {
        for x in 0..label.width {
            let sum: [u32; 4] = std::array::from_fn(|c| label.bgra[((y * label.width + x) * 4) as usize + c] as u32);
            let to = (((top + y) * w + left + x) * 4) as usize;
            for c in 0..3 {
                rgba[to + c] = (sum[2 - c] + rgba[to + c] as u32 * (255 - sum[3]) / 255).min(255) as u8;
            }
        }
    }
    write_png(path, w, h, &rgba)
}

impl SpatilState {
    /// The shell as it stands, without ticking anything else.
    pub(super) fn draw_shell_for_fixture(&mut self) {
        let hud = &mut self.wgpu_state.hud;
        hud.panels.clear();
        hud.text_runs.clear();
        hud.segments.clear();
        self.shell.draw(hud);
        self.wgpu_state.orb_frame = self.shell.frame.clone();
        self.wgpu_state.gap_lines = self.shell.gap_lines();
        self.wgpu_state.drawer_dim = (self.drawer_output().unwrap_or_default(), self.shell.drawer_dim());
    }
}
