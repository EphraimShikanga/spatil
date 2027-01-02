//! Everything the shell draws that no other fixture has: each movement in steps, and each thing that can be
//! pressed under the pointer and with the keys on it.

use std::path::Path;
use std::time::{Duration, Instant};

use smithay::reexports::calloop::EventLoop;
use spatil_hud::menu::MenuNode;
use spatil_hud::render::snapshot::Snapshotter;
use spatil_shell::Shell;
use spatil_shell::card::Panel;
use spatil_shell::closing::{AppIs, Closing, ClosingApp};
use spatil_shell::drawer::DrawerKey;
use spatil_shell::geom::Point;
use spatil_shell::keys::PanelKey;
use spatil_shell::level::LevelKind;
use spatil_shell::low_battery::{Reading, Supply};
use spatil_shell::password::{Asked, PasswordKey};
use spatil_shell::sample::SessionAction;
use spatil_shell::system::NowPlaying;

use super::snapshot::{DESIGN_SCREENS, FRAME_MS, capture_frame, stage};
use crate::shell::agent::AgentPhase;
use crate::state::SpatilState;

const SIZE: (u32, u32) = (1000, 820);
/// Nothing is there.
const AWAY: Point = Point { x: 20.0, y: 20.0 };

struct Stage {
    state: SpatilState,
    event_loop: EventLoop<'static, SpatilState>,
    shooter: Snapshotter,
    clock: f64,
    boot: u64,
    pointer: Point,
    music: bool,
}

impl Stage {
    fn new(out_dir: &Path) -> Result<Self, String> {
        let (mut state, event_loop, shooter) = stage(SIZE, 1, out_dir)?;
        super::drawer::fill(&mut state);
        Ok(Self { state, event_loop, shooter, clock: 1.0e6, boot: 0, pointer: AWAY, music: false })
    }

    fn frame(&mut self) {
        let _ = self.event_loop.dispatch(Some(Duration::ZERO), &mut self.state);
        self.state.last_input = Instant::now();
        let at = self.pointer;
        self.state.shell_do(|f| f.pointer_hover(at));
        self.state.shell_facts();
        self.clock += f64::from(FRAME_MS);
        let f = &mut self.state.shell;
        (f.now_ms, f.passed_ms, f.pointer, f.idle_for_ms, f.timer.now) = (self.clock, FRAME_MS, at, 0.0, self.boot);
        f.system.now_playing = self.music.then(|| NowPlaying { title: "Evening mix".into(), artist: "Someone".into(), playing: true, progress: 0.3, lasts_ms: 0.0 });
        let _ = f.tick_orb(FRAME_MS);
        let _ = f.tick_tooltip(FRAME_MS);
        let _ = f.tick_chooser(FRAME_MS);
        let _ = f.tick_menu(FRAME_MS);
    }

    fn play(&mut self, ms: f32) {
        for _ in 0..(ms / FRAME_MS).ceil() as u32 {
            self.frame();
        }
    }

    fn shoot(&mut self, name: &str) {
        self.state.show_shell();
        self.state.shell.publish_hud_text(&mut self.state.wgpu_state.hud);
        match capture_frame(&self.shooter, &mut self.state, name) {
            Ok(path) => println!("{}", path.display()),
            Err(err) => eprintln!("hud-snapshot {name}: {err}"),
        }
    }

    /// What `start` sets off, in pictures two frames apart.
    fn moves(&mut self, name: &str, pictures: u32, start: impl FnOnce(&mut SpatilState)) {
        start(&mut self.state);
        for i in 1..=pictures {
            self.frame();
            self.frame();
            self.shoot(&format!("{name}-{i:02}"));
        }
    }

    fn rest(&mut self) {
        (self.pointer, self.music, self.boot) = (AWAY, false, 0);
        let f = &mut self.state.shell;
        f.close_closing();
        f.close_drawer();
        f.drop_password();
        f.close_menu();
        f.hide_choice();
        f.hide_hint();
        f.battery_reads(None);
        f.timer = Default::default();
        self.state.reset_for_fixture();
        self.state.prepare_fixture();
        self.play(1500.0);
    }

    /// A picture of what is under the pointer while the button is down on it; `press` must not set it off.
    fn held(&mut self, name: &str, press: fn(&mut Shell, Point)) {
        let at = self.pointer;
        press(&mut self.state.shell, at);
        self.play(40.0);
        self.shoot(name);
    }

    /// The middle of `rect`, for the pointer.
    fn point_at(&mut self, rect: [f32; 4]) {
        self.pointer = Point::new(f64::from(rect[0] + rect[2] * 0.5), f64::from(rect[1] + rect[3] * 0.5));
    }
}

fn closing(apps: &[(&str, AppIs)]) -> Closing {
    let apps = apps.iter().map(|(name, is)| ClosingApp { name: name.to_string(), is: *is }).collect();
    Closing { how: SessionAction::Restart, apps, holds: Vec::new(), saves: false }
}

fn held() -> Closing {
    Closing { holds: vec![("Backup".into(), "Copying your files".into())], ..closing(&[("Writer", AppIs::Closed)]) }
}

fn battery(percent: u8) -> Option<Reading> {
    Some(Reading { percent, seconds: Some(1500), supply: Supply::Draining })
}

fn asked() -> Asked {
    Asked {
        from: Some("kitty".into()),
        wants: "Authentication is needed to run `/usr/bin/true' as the super user".into(),
        people: vec!["Sam".into(), "Amina".into()],
        facts: vec![("Action", "org.freedesktop.policykit.exec".into()), ("Command", "/usr/bin/true".into())],
    }
}

pub fn run_moving(out_dir: &Path) {
    if let Err(err) = moving(out_dir) {
        eprintln!("hud-snapshot moving: {err}");
    }
}

fn moving(out_dir: &Path) -> Result<(), String> {
    let mut stage = Stage::new(out_dir)?;
    // As it is, with less motion, and with none.
    for (how, fades, still, steps) in [("", false, false, 14), ("fades-", true, false, 8), ("still-", false, true, 3)] {
        (stage.state.shell.theme.fades, stage.state.shell.theme.still) = (fades, still);
        let s = &mut stage;
        let name = |what: &str| format!("{how}{what}");

        s.rest();
        s.moves(&name("card-opens"), steps, |state| state.open_card_for_fixture());
        s.play(1200.0);
        s.moves(&name("panel-comes"), steps, |state| state.shell_do(|f| f.card_push(Panel::Wifi)));
        s.play(1200.0);
        s.moves(&name("switch-turns"), steps / 2, |state| state.shell_do(|f| f.card_activate_panel(spatil_shell::card::Target::WifiSwitch)));
        s.moves(&name("panel-goes"), steps, |state| state.shell_do(|f| f.card_escape()));
        s.play(1200.0);
        s.state.shell_do(|f| f.take_keys());
        s.frame();
        // The keys find out where they are while the panel is drawn.
        s.state.show_shell();
        s.moves(&name("ring-slides"), steps / 2, |state| state.shell_do(|f| f.panel_key(PanelKey::Next)));
        s.moves(&name("note-comes"), steps / 2, |state| state.shell_do(|f| f.card_note("Something")));
        s.moves(&name("card-closes"), steps, |state| state.shell_do(|f| f.close_orb()));

        s.rest();
        s.music = true;
        s.moves(&name("music-comes"), steps, |_| {});
        s.play(1200.0);
        if let Some(rect) = s.state.shell.crown_rect() {
            s.point_at(rect);
        }
        s.moves(&name("strip-slides"), steps, |_| {});
        s.moves(&name("strip-gives-way"), steps, |state| state.shell.show_level(LevelKind::Volume, Some((0.62, false))));
        s.pointer = AWAY;
        s.play(1100.0);
        s.moves(&name("volume-goes"), steps + 6, |_| {});

        s.rest();
        s.moves(&name("volume-comes"), steps, |state| state.shell.show_level(LevelKind::Volume, Some((0.62, false))));
        s.moves(&name("volume-mutes"), steps, |state| state.shell.show_level(LevelKind::Volume, Some((0.62, true))));

        s.rest();
        s.moves(&name("message-comes"), steps + 6, |state| state.shell_do(|f| f.demo_alert()));
        s.moves(&name("message-folds"), steps + 2, |state| state.shell.fold_arrival_now());
        for (what, phase) in [
            ("listens", AgentPhase::Listening),
            ("thinks", AgentPhase::Thinking),
            ("plan", AgentPhase::WaitingForYou),
            ("works", AgentPhase::Working { step: 1, total: 3 }),
            ("answers", AgentPhase::Answering),
            ("done", AgentPhase::Done),
        ] {
            let agent = &mut s.state.shell.agent;
            agent.set_transcript("Group my terminal and browser, and bring my editor to me");
            agent.set_plan(&["Group kitty and Firefox".to_string(), "Push them two layers back".to_string(), "Bring Code in front of you".to_string()]);
            agent.set_answer("Done. Code is in front.");
            s.moves(&name(&format!("agent-{what}")), steps + 4, |state| state.shell.agent.script_phase(phase));
        }
        for (what, percent) in [("first", 14), ("last", 4)] {
            s.rest();
            s.moves(&name(&format!("battery-{what}")), steps + 6, |state| state.shell.battery_reads(battery(percent)));
        }
        s.rest();
        s.state.shell.open_drawer(None);
        s.state.shell.drawer_text("timer 1");
        s.state.shell.drawer_key(DrawerKey::Enter);
        s.play(1500.0);
        s.boot = 61_000;
        s.moves(&name("time-is-up"), steps + 6, |_| {});

        s.rest();
        s.moves(&name("closing-comes"), steps, |state| state.shell.show_closing(closing(&[("Writer", AppIs::Asked)])));
        s.moves(&name("closing-grows"), steps, |state| state.shell.show_closing(closing(&[("Writer", AppIs::Stays), ("Paint", AppIs::Frozen)])));
        s.moves(&name("closing-goes"), steps, |state| state.shell.close_closing());
        s.state.shell.show_closing(held());
        s.play(600.0);
        s.moves(&name("lights-out"), steps * 3, |state| state.shell.end_closing(false));

        s.rest();
        s.moves(&name("password-comes"), steps, |state| {
            state.shell.open_password(asked(), None);
            state.shell.password_wanted("Password: ");
        });
        s.state.shell.password_letters(9);
        s.moves(&name("password-wrong"), steps, |state| {
            state.shell.password_wrong();
            state.shell.password_wanted("Password: ");
        });
        s.moves(&name("password-goes"), steps, |state| state.shell.drop_password());

        s.rest();
        s.moves(&name("drawer-comes"), steps + 6, |state| state.shell.open_drawer(None));
        s.play(1000.0);
        s.moves(&name("drawer-goes"), steps, |state| state.shell.close_drawer());

        s.rest();
        let choices = ["Firefox", "Code", "kitty"].map(String::from).to_vec();
        s.moves(&name("names-come"), steps, |state| state.shell.show_choice(choices, 1));
        s.state.shell.hide_choice();
        s.play(600.0);
        s.moves(&name("hint-comes"), steps, |state| state.shell.show_hint("Nothing else is open"));
        s.state.shell.hide_hint();
        s.play(600.0);
        let row = |label: &str| MenuNode { label: label.into(), ..Default::default() };
        let root = MenuNode { children: vec![row("Rename"), row("Delete")], submenu: true, ..Default::default() };
        s.moves(&name("menu-comes"), steps, |state| state.shell.open_menu("m".into(), String::new(), String::new(), root, [400.0, 300.0, 30.0, 30.0]));
        s.state.shell.close_menu();
        s.state.shell.agent.privacy = true;
        s.play(600.0);
        if let Some(rect) = s.state.shell.orb_rect() {
            s.point_at(rect.to_f32());
        }
        s.moves(&name("label-comes"), steps * 3, |_| {});
    }
    Ok(())
}

pub fn run_states(out_dir: &Path) {
    if let Err(err) = states(out_dir) {
        eprintln!("hud-snapshot states: {err}");
    }
}

/// The most keys a panel needs to go all the way round.
const ROUND: usize = 60;

fn states(out_dir: &Path) -> Result<(), String> {
    let mut stage = Stage::new(out_dir)?;
    let s = &mut stage;

    for screen in DESIGN_SCREENS {
        if matches!(screen.name, "Privacy" | "Arrival" | "Level" | "Idle" | "VoiceCard" | "Routing") {
            continue;
        }
        s.rest();
        if screen.name == "Main+Wifi" {
            s.state.open_card_for_fixture();
            s.play(1200.0);
            walk(s, "overview");
            s.state.shell_do(|f| f.card_push(Panel::Wifi));
            s.play(1200.0);
            walk(s, "wifi");
        }
        (screen.run)(&mut s.state, &mut s.event_loop, &|_, _, _| {});
        walk(s, &screen.name.to_lowercase().replace('+', "-"));
    }

    s.rest();
    for (name, told) in [
        ("waits", closing(&[("Writer", AppIs::Asked)])),
        ("one", closing(&[("Writer", AppIs::Stays)])),
        ("two", closing(&[("Writer", AppIs::Stays), ("Paint", AppIs::Frozen)])),
        ("held", held()),
    ] {
        s.state.shell.show_closing(told);
        s.play(1500.0);
        buttons(s, &format!("closing-{name}"), "closing");
        for i in 0..3 {
            s.state.shell.closing_key(PasswordKey::Next);
            s.play(40.0);
            s.shoot(&format!("closing-{name}-keys-{i}"));
        }
        s.state.shell.close_closing();
        s.play(800.0);
    }
    for (name, percent) in [("first", 14), ("last", 4)] {
        s.rest();
        s.state.shell.battery_reads(battery(percent));
        s.play(1800.0);
        buttons(s, &format!("battery-{name}"), "banner");
    }
    for (name, phase) in [("plan", AgentPhase::WaitingForYou), ("answer", AgentPhase::Answering)] {
        s.rest();
        let agent = &mut s.state.shell.agent;
        agent.set_plan(&["Group kitty and Firefox".to_string(), "Push them two layers back".to_string()]);
        agent.set_answer("Done. Code is in front.");
        agent.script_phase(phase);
        s.play(1800.0);
        buttons(s, &format!("banner-{name}"), "banner");
    }
    s.rest();
    s.state.shell.open_password(asked(), None);
    s.state.shell.password_wanted("Password: ");
    s.state.shell.password_letters(5);
    s.play(1500.0);
    s.shoot("password");
    for (i, rect) in rects(&s.state.shell.password_contents()["rects"]).into_iter().enumerate() {
        s.point_at(rect);
        s.play(60.0);
        s.shoot(&format!("password-pointer-{i}"));
        s.held(&format!("password-held-{i}"), Shell::password_press);
        s.state.shell.password_release(AWAY);
    }
    s.pointer = AWAY;
    for i in 0..8 {
        s.state.shell.password_key(PasswordKey::Next);
        s.play(40.0);
        s.shoot(&format!("password-keys-{i}"));
    }
    s.rest();
    s.state.shell.open_drawer(None);
    s.play(1500.0);
    if let Some(rect) = rects(&s.state.shell.drawer_contents()["rows"][1]["rect"]).first() {
        s.point_at(*rect);
        s.held("drawer-held", |f, at| f.drawer_press(at, false, false));
        s.state.shell.drawer_release(AWAY);
    }
    s.rest();
    s.music = true;
    s.play(1500.0);
    if let Some(rect) = s.state.shell.crown_rect() {
        s.point_at(rect);
    }
    s.play(1500.0);
    for (i, rect) in rects(&s.state.shell.crown_report()["buttons"]).into_iter().enumerate() {
        s.point_at(rect);
        s.play(60.0);
        s.shoot(&format!("strip-pointer-{i}"));
        s.held(&format!("strip-held-{i}"), |f, at| {
            f.crown_press(at);
        });
        s.state.shell.let_go();
    }
    Ok(())
}

/// The card as it stands, then each of its things under the pointer, then the keys on each.
fn walk(s: &mut Stage, name: &str) {
    s.pointer = AWAY;
    s.play(100.0);
    s.shoot(name);
    let stops = s.state.shell.card.hits.stops();
    for (i, stop) in stops.iter().enumerate() {
        s.point_at(stop.rect);
        s.play(100.0);
        s.shoot(&format!("{name}-pointer-{i:02}"));
        s.held(&format!("{name}-held-{i:02}"), Shell::card_holds);
        s.state.shell.let_go();
    }
    s.pointer = AWAY;
    s.state.shell_do(|f| f.take_keys());
    s.play(200.0);
    s.state.show_shell();
    let mut first = None;
    for i in 0..ROUND {
        let at = s.state.shell.card_report()["keys"].clone();
        if i > 0 && first.as_ref() == Some(&at) {
            break;
        }
        first.get_or_insert(at);
        s.shoot(&format!("{name}-keys-{i:02}"));
        s.state.shell_do(|f| f.panel_key(PanelKey::Next));
        s.play(200.0);
        s.state.show_shell();
    }
}

/// A card or a banner, and each of its buttons under the pointer.
fn buttons(s: &mut Stage, name: &str, of: &str) {
    s.pointer = AWAY;
    s.play(40.0);
    s.shoot(name);
    for (i, rect) in rects(&s.state.shell.orb_report()[of]["buttons"]).into_iter().enumerate() {
        s.point_at(rect);
        s.play(60.0);
        s.shoot(&format!("{name}-pointer-{i}"));
        // What a banner asks is answered the moment it is pressed.
        if of == "closing" {
            s.held(&format!("{name}-held-{i}"), Shell::closing_press);
            s.state.shell.closing_release(AWAY);
        }
    }
    s.pointer = AWAY;
    s.play(40.0);
}

/// Every rect in a report.
fn rects(value: &serde_json::Value) -> Vec<[f32; 4]> {
    let Some(list) = value.as_array() else {
        return value.as_object().map(|map| map.values().flat_map(rects).collect()).unwrap_or_default();
    };
    let numbers: Vec<f32> = list.iter().filter_map(|n| n.as_f64()).map(|n| n as f32).collect();
    match <[f32; 4]>::try_from(numbers) {
        Ok(rect) if list.len() == 4 => vec![rect],
        _ => list.iter().flat_map(rects).collect(),
    }
}
