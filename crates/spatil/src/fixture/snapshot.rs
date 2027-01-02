//! Drives the real shell state headlessly through the orb's states and snapshots each one.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use smithay::backend::input::ButtonState;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;
use spatil_config::{Corner, SpatilConfig};
use spatil_hud::render::gpu;
use spatil_hud::render::snapshot::{FORMAT, Snapshotter};

use crate::input::drag::BTN_LEFT;
use crate::renderer::{WgpuState, device_features};
use crate::state::SpatilState;

const WIDTH: u32 = 900;
const HEIGHT: u32 = 600;
pub(super) const FRAME_MS: f32 = 1000.0 / 60.0;

/// The time the design shows: hour hand at 76 degrees, minute hand at 192.
pub(super) const MOCKUP_TIME: f32 = 14.0 * 3600.0 + 32.0 * 60.0;

fn pump(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, wall: Duration) {
    pump_with(state, event_loop, wall, |_, _| {});
}

fn pump_with(
    state: &mut SpatilState,
    event_loop: &mut EventLoop<'static, SpatilState>,
    wall: Duration,
    mut each: impl FnMut(&mut SpatilState, f32),
) {
    let start = Instant::now();
    let until = start + wall;
    while Instant::now() < until {
        let _ = event_loop.dispatch(Some(Duration::from_millis(1)), state);
        each(state, start.elapsed().as_secs_f32());
        state.tick_animations(FRAME_MS);
        std::thread::sleep(Duration::from_millis(FRAME_MS as u64));
    }
}

/// Pumps as if the user were present, so ambient never creeps into a state capture.
fn awake(
    state: &mut SpatilState,
    event_loop: &mut EventLoop<'static, SpatilState>,
    wall: Duration,
    mut each: impl FnMut(&mut SpatilState, f32),
) {
    pump_with(state, event_loop, wall, |s, t| {
        s.last_input = Instant::now();
        each(s, t);
    });
}

fn agent_states(
    state: &mut SpatilState,
    event_loop: &mut EventLoop<'static, SpatilState>,
    shot: &dyn Fn(&mut SpatilState, &str),
) {
    use crate::shell::agent::AgentPhase;
    state.dispatch_pointer_motion_absolute(450.0, 120.0);
    let calm = Duration::from_millis(900);

    // The sample conversation.
    let said = "Group my terminal and browser into a research cluster, push it back, and bring my editor to me";
    state.shell.agent.set_plan(&[
        "Group kitty and Firefox into a new constellation, Research".to_string(),
        "Push Research two layers back".to_string(),
        "Bring Code (orb.wgsl) in front of you".to_string(),
    ]);
    state.shell.agent.set_answer("Done. Research is behind you, Code is in front.");
    state.shell.agent.set_transcript(&said[..62]);

    state.shell.agent.script_phase(AgentPhase::Listening);
    awake(state, event_loop, Duration::from_millis(90), |_, _| {});
    shot(state, "10-listening-opening");
    awake(state, event_loop, calm, |_, _| {});
    shot(state, "10-listening");

    state.shell.agent.set_transcript(said);
    state.shell.agent.script_phase(AgentPhase::Thinking);
    awake(state, event_loop, Duration::from_millis(1250), |_, _| {});
    shot(state, "11-thinking");

    state.shell.agent.script_phase(AgentPhase::WaitingForYou);
    awake(state, event_loop, calm, |_, _| {});
    shot(state, "12-waiting");
    state.shell.preview_orb_corner(Corner::TopLeft);
    awake(state, event_loop, calm, |_, _| {});
    shot(state, "12-waiting-top-left");
    state.shell.preview_orb_corner(Corner::BottomRight);
    awake(state, event_loop, calm, |_, _| {});

    state.shell.agent.script_phase(AgentPhase::Working { step: 1, total: 3 });
    awake(state, event_loop, calm, |_, _| {});
    shot(state, "13-working");

    state.shell.agent.script_phase(AgentPhase::Answering);
    awake(state, event_loop, calm, |_, _| {});
    shot(state, "14-answering");

    state.shell.agent.script_phase(AgentPhase::Done);
    awake(state, event_loop, Duration::from_millis(250), |_, _| {});
    shot(state, "15-done-sweeping");
    awake(state, event_loop, Duration::from_millis(1400), |_, _| {});
    shot(state, "16-done-idle");

    state.shell.agent.alerts = 2;
    awake(state, event_loop, calm, |_, _| {});
    shot(state, "17-alert");

    state.shell.agent.focus = true;
    awake(state, event_loop, calm, |_, _| {});
    shot(state, "18-focus");

    state.shell.agent.alerts = 0;
    state.shell.agent.focus = false;
    state.shell.agent.privacy = true;
    awake(state, event_loop, calm, |_, _| {});
    shot(state, "19-privacy");
    state.shell.agent.privacy = false;
}

/// A compositor renderer with no surface; the DRM path builds the same way.
pub(super) fn headless(config: &SpatilConfig, width: u32, height: u32) -> Result<WgpuState, String> {
    let (adapter, device, queue) = gpu::headless(device_features)?;
    Ok(WgpuState::from_device(device, queue, &adapter, FORMAT, width, height, config))
}

/// Snapshots are compared with the design: never tinted, whatever the config says.
pub(super) fn capture_frame(shooter: &Snapshotter, state: &mut SpatilState, name: &str) -> Result<PathBuf, String> {
    let (device, queue) = (state.wgpu_state.device.clone(), state.wgpu_state.queue.clone());
    shooter.capture(&device, &queue, name, |view| {
        let night_light = std::mem::replace(&mut state.wgpu_state.night_light, [1.0; 3]);
        state.render_output(0, view);
        state.wgpu_state.night_light = night_light;
    })
}

/// The fixture's one output: no window, no scanout.
pub(super) fn headless_output(state: &mut SpatilState, size: (u32, u32)) {
    state.add_output(crate::outputs::NewOutput {
        info: crate::output::OutputInfo::nested(size.0 as i32, size.1 as i32, 60_000),
        target: crate::backend::OutputTarget::OnRequest,
        target_size: size,
    });
}

pub fn run(out_dir: &Path) {
    let config = SpatilConfig::load();

    spatil_hud::text::warm_fonts(|| {});
    while !spatil_hud::text::fonts_ready() {
        std::thread::sleep(Duration::from_millis(10));
    }

    let gpu = match headless(&config, WIDTH, HEIGHT) {
        Ok(gpu) => gpu,
        Err(err) => {
            eprintln!("hud-snapshot: {err}");
            return;
        }
    };
    let shooter = match Snapshotter::new(&gpu.device, out_dir, WIDTH, HEIGHT) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("hud-snapshot: {err}");
            return;
        }
    };

    let mut event_loop = EventLoop::<'static, SpatilState>::try_new().expect("event loop");
    let display = Display::<SpatilState>::new().expect("display");
    let mut state = SpatilState::new(
        display.handle(),
        event_loop.handle(),
        event_loop.get_signal(),
        gpu,
        config,
    );
    headless_output(&mut state, (WIDTH, HEIGHT));
    state.shell.preview_orb_corner(Corner::BottomRight);
    state.shell.freeze_orb_clock(MOCKUP_TIME);
    state.rearrange_layers();

    let shot = |state: &mut SpatilState, name: &str| {
        match capture_frame(&shooter, state, name) {
            Ok(path) => println!("{}", path.display()),
            Err(err) => eprintln!("hud-snapshot {name}: {err}"),
        }
    };

    state.dispatch_pointer_motion_absolute(200.0, 200.0);
    pump(&mut state, &mut event_loop, Duration::from_millis(900));
    shot(&mut state, "1-rest");

    let Some(rect) = state.shell.orb_rect() else {
        eprintln!("hud-snapshot: the orb has no rect at {WIDTH}x{HEIGHT}");
        return;
    };
    let centre = (
        rect.x as f64 + rect.w as f64 * 0.5,
        rect.y as f64 + rect.h as f64 * 0.5,
    );
    state.dispatch_pointer_motion_absolute(centre.0, centre.1);
    pump(&mut state, &mut event_loop, Duration::from_millis(400));
    shot(&mut state, "2-hover");

    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
    for step in 1..=3 {
        pump(&mut state, &mut event_loop, Duration::from_millis(60));
        shot(&mut state, &format!("3-opening-{step}"));
    }
    pump(&mut state, &mut event_loop, Duration::from_millis(700));
    shot(&mut state, "3-open");

    if let Some((_, r)) = state.shell.module_slots.first().cloned() {
        state.dispatch_pointer_motion_absolute((r[0] + r[2] * 0.5) as f64, (r[1] + r[3] * 0.5) as f64);
        pump(&mut state, &mut event_loop, Duration::from_millis(300));
        shot(&mut state, "4-tile-hover");
    }
    if let Some(r) = state.shell.card_destination_rect(crate::shell::card::Destination::Calendar) {
        state.dispatch_pointer_motion_absolute((r[0] + r[2] * 0.5) as f64, (r[1] + r[3] * 0.5) as f64);
        state.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
        state.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
        pump(&mut state, &mut event_loop, Duration::from_millis(400));
        shot(&mut state, "5-placeholder");
    }

    state.dispatch_pointer_motion_absolute(centre.0, centre.1);
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
    pump(&mut state, &mut event_loop, Duration::from_millis(600));
    println!("orb click while open closes the card: {}", !state.shell.orb_expanded());
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);

    state.shell.preview_orb_corner(Corner::TopLeft);
    pump(&mut state, &mut event_loop, Duration::from_millis(900));
    shot(&mut state, "6-top-left");
    state.shell.preview_orb_corner(Corner::BottomRight);

    // Off the card first: a click on a tile would launch its control application.
    state.dispatch_pointer_motion_absolute(450.0, 120.0);
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
    state.last_input = Instant::now() - Duration::from_secs(3600);
    pump(&mut state, &mut event_loop, Duration::from_millis(1500));
    shot(&mut state, "7-idle");

    state.last_input = Instant::now();
    agent_states(&mut state, &mut event_loop, &shot);
    gestures(&mut state, &mut event_loop, centre);
    stand_in(&mut state, &mut event_loop, centre, &shot);
    crown(&mut state, &mut event_loop, &shot);
}

fn awake_until(
    state: &mut SpatilState,
    event_loop: &mut EventLoop<'static, SpatilState>,
    limit: Duration,
    done: impl Fn(&SpatilState) -> bool,
) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done(state) {
            return true;
        }
        awake(state, event_loop, Duration::from_millis(50), |_, _| {});
    }
    done(state)
}

/// Holds the orb with no agent and no IPC: the stand-in plays the whole sample conversation.
fn stand_in(
    state: &mut SpatilState,
    event_loop: &mut EventLoop<'static, SpatilState>,
    centre: (f64, f64),
    shot: &dyn Fn(&mut SpatilState, &str),
) {
    use crate::shell::agent::AgentPhase;
    use crate::shell::banner::BannerButton;
    state.shell.agent.script_phase(AgentPhase::Idle);
    state.shell.agent.set_transcript("");
    state.shell.agent.set_plan(&[]);
    state.shell.agent.set_answer("");
    state.dispatch_pointer_motion_absolute(centre.0, centre.1);
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
    awake(state, event_loop, Duration::from_millis(1800), |_, _| {});
    shot(state, "30-hold-listening");
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
    awake(state, event_loop, Duration::from_millis(700), |_, _| {});
    shot(state, "31-released-thinking");
    let plan = awake_until(state, event_loop, Duration::from_secs(6), |s| s.shell.agent.phase() == AgentPhase::WaitingForYou);
    println!("the stand-in brings a plan: {plan}");
    awake(state, event_loop, Duration::from_millis(700), |_, _| {});
    shot(state, "32-plan");
    if let Some(r) = state.shell.banner_button(BannerButton::DoIt) {
        state.dispatch_pointer_motion_absolute((r[0] + r[2] * 0.5) as f64, (r[1] + r[3] * 0.5) as f64);
        state.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
        state.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
    }
    state.dispatch_pointer_motion_absolute(450.0, 120.0);
    awake_until(state, event_loop, Duration::from_secs(6), |s| {
        matches!(s.shell.agent.phase(), AgentPhase::Working { step: 1, .. })
    });
    awake(state, event_loop, Duration::from_millis(600), |_, _| {});
    shot(state, "33-working");
    let answer = awake_until(state, event_loop, Duration::from_secs(10), |s| s.shell.agent.phase() == AgentPhase::Answering);
    println!("then the answer: {answer}");
    awake(state, event_loop, Duration::from_millis(900), |_, _| {});
    shot(state, "34-answering");
    awake_until(state, event_loop, Duration::from_secs(12), |s| s.shell.agent.phase() == AgentPhase::Done);
    awake(state, event_loop, Duration::from_millis(250), |_, _| {});
    shot(state, "35-sweeping-home");
    let home = awake_until(state, event_loop, Duration::from_secs(5), |s| s.shell.agent.phase() == AgentPhase::Idle);
    println!("and home to the time: {home}");
}

fn crown(
    state: &mut SpatilState,
    event_loop: &mut EventLoop<'static, SpatilState>,
    shot: &dyn Fn(&mut SpatilState, &str),
) {
    use crate::shell::agent::AgentPhase;
    use spatil_services::mpris::{NowPlaying, Playback, Track};
    state.shell.agent.script_phase(AgentPhase::Idle);
    state.dispatch_pointer_motion_absolute(450.0, 120.0);
    println!("now playing on the session bus: {}", state.orb_report()["crown"]["now_playing"]);
    // A sample track; its art is a flat colour.
    let track = |playback| NowPlaying {
        bus: "snapshot".to_string(),
        track: Track {
            title: "Slow Afternoon".to_string(),
            artist: "Lua Ensemble".to_string(),
            art_url: String::new(),
            length_us: 200_000_000,
        },
        playback,
        position_us: 76_000_000,
        rate: 0.0,
        at: Instant::now(),
    };
    let art = spatil_services::tray::TrayPixmap {
        width: 64,
        height: 64,
        bgra: [0x3D, 0x70, 0xC2, 0xFF].repeat(64 * 64),
    };
    // The live session bus keeps reporting real players; hold the sample in place.
    let playing = move |s: &mut SpatilState, playback| {
        s.set_now_playing(Some(track(playback)));
        s.set_crown_art(Some(&art));
    };
    let calm = Duration::from_millis(900);
    let hold = |state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, playback| {
        awake(state, event_loop, calm, |s, _| playing(s, playback));
    };
    hold(state, event_loop, Playback::Playing);
    shot(state, "20-crown");

    if let Some(r) = state.shell.crown_rect() {
        state.dispatch_pointer_motion_absolute((r[0] + r[2] * 0.5) as f64, (r[1] + r[3] * 0.5) as f64);
    }
    hold(state, event_loop, Playback::Playing);
    shot(state, "21-crown-strip");
    hold(state, event_loop, Playback::Paused);
    shot(state, "22-crown-paused");

    state.dispatch_pointer_motion_absolute(450.0, 120.0);
    let orb = state.shell.orb_rect().expect("orb");
    let (cx, cy) = (orb.x as f64 + 28.0, orb.y as f64 + 28.0);
    state.dispatch_pointer_motion_absolute(cx, cy);
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
    hold(state, event_loop, Playback::Playing);
    if let Some(r) = state.shell.crown_rect() {
        state.dispatch_pointer_motion_absolute((r[0] + r[2] * 0.5) as f64, (r[1] + r[3] * 0.5) as f64);
    }
    hold(state, event_loop, Playback::Playing);
    shot(state, "23-crown-card");
    state.shell.close_orb();
    state.set_now_playing(None);
}

fn gestures(
    state: &mut SpatilState,
    event_loop: &mut EventLoop<'static, SpatilState>,
    centre: (f64, f64),
) {
    use crate::shell::agent::AgentPhase;
    state.shell.agent.set_phase(AgentPhase::Idle);
    state.dispatch_pointer_motion_absolute(centre.0, centre.1);
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
    awake(state, event_loop, Duration::from_millis(450), |_, _| {});
    println!("holding the orb listens: {}", state.shell.agent.phase() == AgentPhase::Listening);
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
    println!("letting go sends: {}", state.shell.agent.phase() == AgentPhase::Thinking);

    state.shell.agent.set_phase(AgentPhase::Idle);
    let was_open = state.shell.orb_expanded();
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
    awake(state, event_loop, Duration::from_millis(120), |_, _| {});
    state.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
    println!("a quick click toggles the card: {}", state.shell.orb_expanded() != was_open);
    state.shell.close_orb();
    awake(state, event_loop, Duration::from_millis(500), |_, _| {});

    use crate::shell::banner::BannerButton;
    let click = |state: &mut SpatilState, r: [f32; 4]| {
        state.dispatch_pointer_motion_absolute((r[0] + r[2] * 0.5) as f64, (r[1] + r[3] * 0.5) as f64);
        state.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
        state.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
    };
    state.shell.agent.set_phase(AgentPhase::WaitingForYou);
    awake(state, event_loop, Duration::from_millis(900), |_, _| {});
    if let Some(r) = state.shell.banner_button(BannerButton::DoIt) {
        click(state, r);
    }
    println!(
        "Do it starts working: {}",
        matches!(state.shell.agent.phase(), AgentPhase::Working { step: 0, total: 3 })
    );
    state.shell.agent.set_phase(AgentPhase::Answering);
    awake(state, event_loop, Duration::from_millis(900), |_, _| {});
    if let Some(r) = state.shell.banner_button(BannerButton::Undo) {
        click(state, r);
    }
    println!("Undo ends the answer: {}", state.shell.agent.phase() == AgentPhase::Done);
}

/// The design viewport.
pub const DESIGN_W: u32 = 440;
pub const DESIGN_H: u32 = 820;

/// Simulated time: every motion runs on `dt`, so the fixture needs no wall clock.
pub fn settle(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, ms: f32) {
    for _ in 0..(ms / FRAME_MS).ceil() as usize {
        let _ = event_loop.dispatch(Some(Duration::ZERO), state);
        state.last_input = Instant::now();
        state.tick_animations(FRAME_MS);
    }
}

/// Which part of a reference image a frame is, and where that part is in our frame.
#[derive(serde::Serialize)]
pub struct Crop {
    pub reference: &'static str,
    /// [x, y, w, h] in our 440x820 frame.
    pub ours: [f32; 4],
    /// [x, y] of the same region in the reference.
    pub at: [f32; 2],
}

pub type Shot<'a> = dyn Fn(&mut SpatilState, &str, Option<Crop>) + 'a;

/// One design screen: how to bring it up from a closed orb, and what to capture.
pub struct DesignScreen {
    pub name: &'static str,
    pub run: fn(&mut SpatilState, &mut EventLoop<'static, SpatilState>, &Shot<'_>),
}

fn main_and_wifi(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    state.open_card_for_fixture();
    settle(state, event_loop, 1200.0);
    shot(state, "main", None);
    state.fixture_push_wifi();
    settle(state, event_loop, 110.0);
    shot(state, "push-mid", None);
    settle(state, event_loop, 1200.0);
    state.fixture_expand_password();
    settle(state, event_loop, 2000.0);
    shot(state, "wifi", None);
}

/// Opens the card and pushes `panel`, settled, as the design shows it.
fn open_panel(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, panel: crate::shell::card::Panel) {
    state.open_card_for_fixture();
    settle(state, event_loop, 1200.0);
    state.shell_do(|f| f.card_push(panel));
    settle(state, event_loop, 1500.0);
}

fn bluetooth(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    open_panel(state, event_loop, crate::shell::card::Panel::Bluetooth);
    shot(state, "bluetooth", None);
}

fn sound(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    open_panel(state, event_loop, crate::shell::card::Panel::Sound);
    shot(state, "sound", None);
}

fn power(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    open_panel(state, event_loop, crate::shell::card::Panel::Battery);
    shot(state, "power", None);
    // A computer without a battery, and one without power modes too.
    state.shell.sources.battery = crate::shell::sample::Source::Live;
    state.shell.control.battery = None;
    for (name, modes) in [("no-battery", Some((Some(1), [true; 3]))), ("no-power", None)] {
        state.shell.system.power.modes = modes;
        state.shell_do(|f| f.card.reset());
        open_panel(state, event_loop, crate::shell::card::Panel::Battery);
        if modes.is_some() {
            shot(state, &format!("power-{name}"), None);
        }
        state.shell_do(|f| f.card.reset());
        settle(state, event_loop, 1500.0);
        shot(state, &format!("main-{name}"), None);
    }
}

fn session(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    open_panel(state, event_loop, crate::shell::card::Panel::Session);
    state.shell_do(|f| f.card_activate_panel(crate::shell::card::Target::SessionRow(crate::shell::sample::SessionAction::ShutDown)));
    settle(state, event_loop, 1500.0);
    shot(state, "session", None);
}

fn capture(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    open_panel(state, event_loop, crate::shell::card::Panel::Capture);
    shot(state, "capture", None);
}

/// Frame 1 is the closed orb with its light, frame 2 the card's top rows.
fn privacy(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    state.shell.agent.privacy = true;
    settle(state, event_loop, 900.0);
    shot(state, "privacy-1", Some(Crop { reference: "Privacy", ours: [0.0, 520.0, 440.0, 300.0], at: [0.0, 0.0] }));
    state.open_card_for_fixture();
    settle(state, event_loop, 1500.0);
    let card = state.shell.card_rect().unwrap_or([48.0, 0.0, 380.0, 0.0]);
    shot(state, "privacy-2", Some(Crop { reference: "Privacy", ours: [card[0], card[1], 380.0, 116.0], at: [30.0, 422.0] }));
}

/// The banner out, folded into the dot, and the hollow ring under Focus.
fn arrival(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    state.shell_do(|f| f.demo_alert());
    settle(state, event_loop, 1200.0);
    shot(state, "arrival-1", Some(Crop { reference: "Arrival", ours: [0.0, 548.0, 440.0, 272.0], at: [0.0, 0.0] }));
    settle(state, event_loop, crate::shell::banner::ALERT_HOLD_MS + 600.0);
    shot(state, "arrival-2", Some(Crop { reference: "Arrival", ours: [0.0, 548.0, 440.0, 272.0], at: [0.0, 274.0] }));
    state.shell.agent.focus = true;
    settle(state, event_loop, 900.0);
    shot(state, "arrival-3", Some(Crop { reference: "Arrival", ours: [0.0, 548.0, 440.0, 272.0], at: [0.0, 548.0] }));
}

/// Level, one crop per design frame. Frames 1-6 are the closed orb (24px from the frame's
/// corner, as ours is from the screen's); frame 7 is compared on the card's foot.
fn level(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    use crate::shell::agent::AgentPhase;
    let frame = |top: f32, height: f32| Crop { reference: "Level", ours: [0.0, 740.0 - (height - 80.0), 440.0, height], at: [0.0, top] };
    let show = |state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, name: &str, kind: &str, args: &[f32], crop: Crop| {
        state.level_command(kind, args);
        settle(state, event_loop, 1200.0);
        shot(state, name, Some(crop));
    };
    show(state, event_loop, "level-1", "volume", &[0.62], frame(0.0, 196.0));
    show(state, event_loop, "level-2", "volume", &[0.62, 1.0], frame(198.0, 176.0));
    show(state, event_loop, "level-3", "brightness", &[0.40], frame(376.0, 176.0));
    show(state, event_loop, "level-4", "mic", &[0.0, 1.0], frame(554.0, 176.0));
    show(state, event_loop, "level-5", "layout", &[], frame(732.0, 176.0));
    // Frame 6 is the agent working (the 0.45 arc) with the banner kept back for this frame.
    state.shell.agent.script_phase(AgentPhase::Working { step: 9, total: 20 });
    state.shell.hold_banner_back(true);
    show(state, event_loop, "level-6", "volume", &[0.62], frame(910.0, 176.0));
    state.shell.hold_banner_back(false);
    state.shell.agent.script_phase(AgentPhase::Idle);
    state.open_card_for_fixture();
    settle(state, event_loop, 1200.0);
    show(state, event_loop, "level-7", "volume", &[0.62], Crop { reference: "Level", ours: [48.0, 740.0, 380.0, 68.0], at: [48.0, 1382.0] });
}

/// Idle: kept awake, then dimmed with the countdown to the lock, then to sleep. Frame 3's upper
/// strip (screen off next) is drawn in the strip's own place and compared where the design has it.
fn idle(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    use spatil_shell::idle::IdleNext;
    // Each frame's orb is 24px from its bottom-right corner, as ours is from the screen's.
    let frame = |top: f32, height: f32| Crop { reference: "Idle", ours: [0.0, 820.0 - height, 440.0, height], at: [0.0, top] };
    let dimmed = |state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, next: IdleNext, left_s: f64| {
        state.fixture_idle(Some((next, left_s)));
        settle(state, event_loop, 1500.0);
        // Again, so the countdown reads exactly this on the shot's frame.
        state.fixture_idle(Some((next, left_s)));
    };
    settle(state, event_loop, 900.0);
    shot(state, "idle-1", Some(frame(0.0, 196.0)));
    dimmed(state, event_loop, IdleNext::Lock, 28.0);
    shot(state, "idle-2", Some(frame(198.0, 296.0)));
    dimmed(state, event_loop, IdleNext::Sleep, 12.0);
    shot(state, "idle-3", Some(frame(496.0, 314.0)));
    dimmed(state, event_loop, IdleNext::ScreenOff, 12.0);
    shot(state, "idle-3-screen-off", Some(Crop { reference: "Idle", ours: [152.0, 738.0, 204.0, 58.0], at: [152.0, 662.0] }));
}

fn alerts(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    open_panel(state, event_loop, crate::shell::card::Panel::Alerts);
    shot(state, "alerts", None);
}

fn calendar(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    open_panel(state, event_loop, crate::shell::card::Panel::Calendar);
    shot(state, "calendar", None);
}

fn windows(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    open_panel(state, event_loop, crate::shell::card::Panel::Windows);
    shot(state, "windows", None);
}

fn displays(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    open_panel(state, event_loop, crate::shell::card::Panel::Displays);
    shot(state, "displays", None);
}

fn map(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    open_panel(state, event_loop, crate::shell::card::Panel::Map);
    shot(state, "map", None);
}

/// Typing mode with the design's request in the focused input.
fn agent_ask(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    state.open_card_for_fixture();
    settle(state, event_loop, 1200.0);
    state.shell_do(|f| f.open_typing("Group my terminal and browser into a research cluster"));
    state.shell_do(|f| f.hud_input_key(spatil_hud::widgets::InputKey::Home));
    settle(state, event_loop, 1500.0);
    shot(state, "agentask", None);
}

fn agent_plan(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    open_panel(state, event_loop, crate::shell::card::Panel::AgentPlan);
    shot(state, "agentplan", None);
}

/// Step 2 of 3 under way, the rim a third full.
fn agent_run(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    open_panel(state, event_loop, crate::shell::card::Panel::AgentRun);
    state.shell.card.ask.flow = crate::shell::panels::agent::Flow::Running { step: 1, ms: -60_000.0 };
    state.shell_do(|f| f.script_run_step(1));
    settle(state, event_loop, 1200.0);
    shot(state, "agentrun", None);
}

/// Holding the Foot's orb with the card open (compared on the foot strip).
fn voice_card(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, shot: &Shot<'_>) {
    state.open_card_for_fixture();
    settle(state, event_loop, 1200.0);
    let said = state.shell.demo.voice_transcript.clone();
    state.shell.agent.set_transcript(&said);
    state.shell.agent.script_phase(crate::shell::agent::AgentPhase::Listening);
    // The reference shows the voice marks 1.5s into their animation; the shot itself adds the last frame.
    settle(state, event_loop, 1500.0 - FRAME_MS);
    shot(state, "voicecard", Some(Crop { reference: "VoiceCard", ours: [48.0, 740.0, 380.0, 68.0], at: [48.0, 740.0] }));
}

/// The Overview's routing: each target pushes its panel.
fn routing(state: &mut SpatilState, event_loop: &mut EventLoop<'static, SpatilState>, _shot: &Shot<'_>) {
    use crate::shell::card::{Destination, Panel, Target, Toggle};
    let cases = [
        (Target::BluetoothText, Panel::Bluetooth),
        (Target::Battery, Panel::Battery),
        (Target::Output, Panel::Sound),
        (Target::Power, Panel::Session),
        (Target::Toggle(Toggle::Capture), Panel::Capture),
        (Target::Destination(Destination::Alerts), Panel::Alerts),
        (Target::Destination(Destination::Calendar), Panel::Calendar),
        (Target::Destination(Destination::Windows), Panel::Windows),
        (Target::Destination(Destination::Map), Panel::Map),
    ];
    for (target, panel) in cases {
        state.reset_for_fixture();
        state.open_card_for_fixture();
        settle(state, event_loop, 300.0);
        state.shell_do(|f| f.card_activate(target.clone()));
        let ok = state.shell.card.top() == panel;
        println!("overview routing {target:?} -> {panel:?}: {}", if ok { "ok" } else { "FAILED" });
    }
}

/// Every screen the fixture renders, in order. Later stages add theirs here.
pub const DESIGN_SCREENS: &[DesignScreen] = &[
    DesignScreen { name: "Main+Wifi", run: main_and_wifi },
    DesignScreen { name: "Bluetooth", run: bluetooth },
    DesignScreen { name: "Sound", run: sound },
    DesignScreen { name: "Power", run: power },
    DesignScreen { name: "Session", run: session },
    DesignScreen { name: "Capture", run: capture },
    DesignScreen { name: "Privacy", run: privacy },
    DesignScreen { name: "Arrival", run: arrival },
    DesignScreen { name: "Level", run: level },
    DesignScreen { name: "Idle", run: idle },
    DesignScreen { name: "Alerts", run: alerts },
    DesignScreen { name: "Calendar", run: calendar },
    DesignScreen { name: "Windows", run: windows },
    DesignScreen { name: "Map", run: map },
    DesignScreen { name: "Displays", run: displays },
    DesignScreen { name: "AgentAsk", run: agent_ask },
    DesignScreen { name: "AgentPlan", run: agent_plan },
    DesignScreen { name: "AgentRun", run: agent_run },
    DesignScreen { name: "VoiceCard", run: voice_card },
    DesignScreen { name: "Routing", run: routing },
];

/// `--fixture design`: every design screen at the design's viewport and sample data, at 1x and
/// 2x, with a layout record of every rect drawn, for `tests/control_centre_fidelity.py`.
/// `frames` also writes each capture's HUD as data (`<name>.hudframe.json`) for the website.
pub fn run_design_fixture(out_dir: &Path, only: Option<&str>, frames: bool) {
    for scale in [1u32, 2] {
        if let Err(err) = design_fixture_at(out_dir, scale, only, frames) {
            eprintln!("hud-snapshot fixture @{scale}x: {err}");
        }
    }
}

/// `--fixture larger`: the same screens twice as large on two monitors, where many panels don't
/// fit, in the corner at the bottom and one at the top.
pub fn run_larger_fixture(out_dir: &Path, only: Option<&str>) {
    for (w, h) in [(1920, 1080), (1280, 800)] {
        if let Err(err) = larger_at(out_dir, (w, h), only) {
            eprintln!("hud-snapshot fixture at {w}x{h}: {err}");
        }
    }
}

fn larger_at(out_dir: &Path, (w, h): (u32, u32), only: Option<&str>) -> Result<(), String> {
    let (mut state, mut event_loop, shooter) = stage((w, h), 1, out_dir)?;
    for (corner, cname) in [(Corner::BottomRight, "bottom"), (Corner::TopLeft, "top")] {
        let shot = |state: &mut SpatilState, name: &str, _crop: Option<Crop>| {
            state.tick_animations(FRAME_MS);
            match capture_frame(&shooter, state, &format!("{h}-{cname}-{name}")) {
                Ok(path) => println!("{}", path.display()),
                Err(err) => eprintln!("hud-snapshot {name}: {err}"),
            }
        };
        for screen in DESIGN_SCREENS.iter().filter(|s| s.name != "Routing") {
            if only.is_some_and(|o| !screen.name.split('+').any(|n| n.eq_ignore_ascii_case(o))) {
                continue;
            }
            state.shell.preview_orb_corner(corner);
            state.reset_for_fixture();
            settle(&mut state, &mut event_loop, 900.0);
            (screen.run)(&mut state, &mut event_loop, &shot);
        }
    }
    Ok(())
}

/// A fresh compositor state at the design viewport, as the fixture and the corner runs use it.
fn design_state(scale: u32, out_dir: &Path) -> Result<(SpatilState, EventLoop<'static, SpatilState>, Snapshotter), String> {
    stage((DESIGN_W * scale, DESIGN_H * scale), scale, out_dir)
}

pub(super) fn stage((w, h): (u32, u32), scale: u32, out_dir: &Path) -> Result<(SpatilState, EventLoop<'static, SpatilState>, Snapshotter), String> {
    let mut config = SpatilConfig::load();
    config.output = vec![spatil_config::OutputEntry { connector: "nested".into(), scale: scale as f64, ..Default::default() }];
    // The design's orb sits 24px from both edges, so the card lands 12px from them.
    config.shell.orb_margin = 24.0;
    config.shell.orb_size = 56.0;
    config.shell.orb_enabled = true;

    spatil_hud::text::warm_fonts(|| {});
    while !spatil_hud::text::fonts_ready() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut gpu = headless(&config, w, h)?;
    gpu.hud.scale = scale as f32 * config.seeing.size;
    gpu.hud.keep_icon_pixels();
    gpu.flat_backdrop = Some(spatil_config::parse_hex_color("#0A0A0C"));
    let shooter = Snapshotter::new(&gpu.device, out_dir, w, h)?;

    let event_loop = EventLoop::<'static, SpatilState>::try_new().map_err(|e| e.to_string())?;
    let display = Display::<SpatilState>::new().map_err(|e| e.to_string())?;
    let mut state = SpatilState::new(display.handle(), event_loop.handle(), event_loop.get_signal(), gpu, config);
    headless_output(&mut state, (w, h));
    // The display must outlive the state's handle; the fixture is one short process.
    std::mem::forget(display);
    state.shell.preview_orb_corner(Corner::BottomRight);
    state.shell.freeze_orb_clock(MOCKUP_TIME);
    state.shell.use_samples();
    state.prepare_fixture();
    state.rearrange_layers();
    state.dispatch_pointer_motion_absolute(20.0, 20.0);
    Ok((state, event_loop, shooter))
}

fn design_fixture_at(out_dir: &Path, scale: u32, only: Option<&str>, frames: bool) -> Result<(), String> {
    let (mut state, mut event_loop, shooter) = design_state(scale, out_dir)?;
    let suffix = if scale == 1 { String::new() } else { format!("@{scale}x") };
    let shot = |state: &mut SpatilState, name: &str, crop: Option<Crop>| {
        state.shell.hud_log.enable(scale == 1);
        state.shell.hud_log.clear();
        // One more frame so the log holds exactly what this capture shows.
        state.tick_animations(FRAME_MS);
        match capture_frame(&shooter, state, &format!("{name}{suffix}")) {
            Ok(path) => println!("{}", path.display()),
            Err(err) => eprintln!("hud-snapshot {name}: {err}"),
        }
        if frames {
            let path = out_dir.join(format!("{name}{suffix}.hudframe.json"));
            if let Err(err) = std::fs::write(&path, hud_frame(&state.wgpu_state)) {
                eprintln!("hud-snapshot {}: {err}", path.display());
            }
        }
        if scale == 1 {
            let path = out_dir.join(format!("{name}.layout.json"));
            if let Err(err) = std::fs::write(&path, state.shell.hud_log.json()) {
                eprintln!("hud-snapshot {}: {err}", path.display());
            }
            if let Some(crop) = crop {
                let path = out_dir.join(format!("{name}.crop.json"));
                let _ = std::fs::write(&path, serde_json::to_string_pretty(&crop).unwrap_or_default());
            }
        }
        state.shell.hud_log.enable(false);
    };

    for screen in DESIGN_SCREENS {
        if only.is_some_and(|o| !screen.name.split('+').any(|n| n.eq_ignore_ascii_case(o))) {
            continue;
        }
        state.reset_for_fixture();
        settle(&mut state, &mut event_loop, 900.0);
        (screen.run)(&mut state, &mut event_loop, &shot);
    }

    if scale == 1 && only.is_none() {
        // Every screen again in the other corners (the layout's mirroring rules), unchecked
        // against the references, for looking at.
        for (corner, cname) in [(Corner::TopLeft, "top-left"), (Corner::TopRight, "top-right"), (Corner::BottomLeft, "bottom-left")] {
            let corner_shot = |state: &mut SpatilState, name: &str, _crop: Option<Crop>| {
                shot(state, &format!("corner-{cname}-{name}"), None);
            };
            for screen in DESIGN_SCREENS.iter().filter(|s| s.name != "Routing") {
                state.shell.preview_orb_corner(corner);
                state.reset_for_fixture();
                settle(&mut state, &mut event_loop, 900.0);
                (screen.run)(&mut state, &mut event_loop, &corner_shot);
            }
        }
        state.shell.preview_orb_corner(Corner::BottomRight);
    }
    Ok(())
}

fn hud_frame(gpu: &WgpuState) -> String {
    let orb = gpu.orb_frame.as_ref().map(|frame| {
        let screen = [gpu.hud.width.max(1) as f32, gpu.hud.height.max(1) as f32];
        bytemuck::cast_slice(&[spatil_shell::frame::uniform(frame, &gpu.orb, screen, gpu.hud.scale)]).to_vec()
    });
    let clear = gpu.flat_backdrop.unwrap_or([0.0, 0.0, 0.0, 1.0]);
    serde_json::to_string(&spatil_hud::frame::HudFrame::capture(&gpu.hud, clear, orb)).unwrap_or_default()
}

impl SpatilState {
    /// Toggle states and stand-in tray pixmaps the design's sample data implies.
    pub(super) fn prepare_fixture(&mut self) {
        self.shell.card.keep_awake = true;
        self.shell.agent.focus = false;
        let scale = self.wgpu_state.hud.scale;
        for (key, name) in [("dest:fixture:cloud", "tray-cloud"), ("dest:fixture:chat", "tray-chat"), ("dest:fixture:shield", "tray-shield")] {
            let icon = spatil_hud::icons::markup(name).and_then(|svg| spatil_hud::icons::rasterize(svg, scale));
            if let Some(icon) = icon {
                self.wgpu_state.hud.upload_tray_icon(key.to_string(), icon.width, icon.height, &icon.bgra);
            }
        }
    }

    pub(super) fn open_card_for_fixture(&mut self) {
        self.shell_do(|f| f.open_orb());
    }

    /// Back to a closed orb with the design's demo data and nothing pending.
    pub(super) fn reset_for_fixture(&mut self) {
        self.shell.close_orb();
        self.shell.card.reset();
        self.shell.use_samples();
        self.shell.agent.script_phase(crate::shell::agent::AgentPhase::Idle);
        self.shell.agent.focus = false;
        self.shell.agent.privacy = false;
        self.shell.agent.alerts = 0;
        self.shell.card.keep_awake = true;
        self.shell.card.ask = Default::default();
        self.shell.banner.arrival = None;
        self.shell.hold_banner_back(false);
        self.shell.level = Default::default();
        self.fixture_idle(None);
        self.dispatch_pointer_motion_absolute(20.0, 20.0);
    }

    fn fixture_push_wifi(&mut self) {
        self.shell_do(|f| f.card_push(crate::shell::card::Panel::Wifi));
    }

    /// HomeNet-5G open for a password, eight characters typed (the design's "hunter22").
    fn fixture_expand_password(&mut self) {
        self.shell_do(|f| f.card_activate(crate::shell::card::Target::Network("HomeNet-5G".to_string())));
        self.shell_do(|f| f.hud_input_text("hunter22"));
    }
}
