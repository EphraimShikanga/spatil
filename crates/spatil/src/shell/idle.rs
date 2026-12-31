//! Idle: which inhibitors count, the hold on idle, and Spatil's stages (dim, lock, screen off, suspend).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use hecs::Entity;
use smithay::desktop::{WindowSurfaceType, find_popup_root_surface, layer_map_for_output};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use spatil_shell::idle::IdleNext;
use spatil_services::idle::{Act, Facts as StageFacts, Machine, Plan, Stage};

use crate::shell::output_power::PowerCause;
use crate::outputs::quad_in_view;
use crate::scene::components::{Popup, Transform, WaylandSurface};
use crate::redraw::Next;
use crate::state::SpatilState;

/// How often the stages and the lock screen are checked, drawn or not.
const POLICY_EVERY: Duration = Duration::from_millis(250);

/// Why an inhibitor counts, or why it doesn't.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Visible,
    Locked,
    Gone,
    Unmapped,
    /// A window of another family has the screen.
    Behind(u32),
    OutOfView,
}

impl Why {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Locked => "locked",
            Self::Gone => "gone",
            Self::Unmapped => "unmapped",
            Self::Behind(_) => "behind",
            Self::OutOfView => "out_of_view",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Facts {
    pub locked: bool,
    pub alive: bool,
    pub mapped: bool,
    pub in_view: bool,
    pub hidden_by: Option<u32>,
}

pub fn verdict(facts: &Facts) -> Why {
    if facts.locked {
        Why::Locked
    } else if !facts.alive {
        Why::Gone
    } else if !facts.mapped {
        Why::Unmapped
    } else if let Some(window) = facts.hidden_by {
        Why::Behind(window)
    } else if !facts.in_view {
        Why::OutOfView
    } else {
        Why::Visible
    }
}

#[derive(Debug, Clone)]
pub struct InhibitorReport {
    pub surface: String,
    pub window_id: Option<u32>,
    pub app_id: String,
    pub name: String,
    pub why: Why,
}

#[derive(Debug, Default)]
pub struct IdleHolds {
    /// One entry per live inhibitor object, so a surface with two holds until both go.
    pub surfaces: Vec<WlSurface>,
    pub report: Vec<InhibitorReport>,
    /// app_id → desktop-entry Name, or the app_id when there is no entry.
    names: HashMap<String, String>,
}

enum Owner {
    Window(Entity),
    Layer,
    Lock,
    Unknown,
}

impl SpatilState {
    pub fn add_idle_inhibitor(&mut self, surface: WlSurface) {
        self.idle_holds.surfaces.push(surface);
    }

    pub fn remove_idle_inhibitor(&mut self, surface: &WlSurface) {
        if let Some(i) = self.idle_holds.surfaces.iter().position(|s| s == surface) {
            self.idle_holds.surfaces.remove(i);
        }
    }

    /// Once a frame: what each inhibitor's surface looks like now, then the hold. Cheap enough
    /// (a handful of matrix products) that it simply runs every frame while any exist, which
    /// covers commits, maps, minimizing, presentation and camera motion alike.
    pub fn tick_idle_holds(&mut self) {
        let surfaces = std::mem::take(&mut self.idle_holds.surfaces);
        let alive: Vec<WlSurface> = surfaces.into_iter().filter(|s| s.is_alive()).collect();
        let report: Vec<InhibitorReport> = alive.iter().map(|s| self.inhibitor_report(s)).collect();
        self.idle_holds.surfaces = alive;
        self.idle_holds.report = report;

        let mut apps: Vec<String> = Vec::new();
        for entry in self.idle_holds.report.iter().filter(|r| r.why == Why::Visible) {
            if !apps.contains(&entry.name) {
                apps.push(entry.name.clone());
            }
        }
        if self.recording() && self.config.recording.stay_awake {
            apps.push("the recording".into());
        }
        self.shell.kept_by = apps;
        let held = self.idle_held();
        self.idle_notifier_state.set_is_inhibited(held);
    }

    /// An inhibitor counts, or Keep awake is on.
    pub fn idle_held(&self) -> bool {
        self.shell.kept_awake()
    }

    fn inhibitor_report(&mut self, surface: &WlSurface) -> InhibitorReport {
        let owner = self.inhibitor_owner(surface);
        let mut facts = Facts { locked: self.session_locked(), alive: surface.is_alive(), ..Facts::default() };
        let mut window_id = None;
        let mut app_id = String::new();
        match owner {
            Owner::Window(entity) => {
                let window = self.world.get::<&Popup>(entity).map(|p| p.root).unwrap_or(entity);
                let root = self.family_root(window);
                window_id = self.world.get::<&WaylandSurface>(root).ok().map(|s| s.window_id);
                if let Some(toplevel) = self.toplevel_for(root) {
                    app_id = crate::handlers::foreign_toplevel_list::title_and_app_id(toplevel.wl_surface()).1;
                }
                if let Ok(s) = self.world.get::<&WaylandSurface>(entity) {
                    facts.mapped = s.visible && !s.closing;
                }
                facts.hidden_by = self.raised_over(root);
                facts.in_view = self.world.get::<&Transform>(entity).is_ok_and(|t| {
                    self.outputs.iter().any(|o| quad_in_view(t.world_matrix, o.camera.build_view_projection_matrix()))
                });
            }
            Owner::Layer => {
                facts.mapped = true;
                facts.in_view = true;
            }
            // A lock surface's inhibitor never counts: locked, no client's does.
            Owner::Lock => facts.locked = true,
            Owner::Unknown => {}
        }
        let name = self.app_name(&app_id);
        InhibitorReport { surface: format!("{:?}", surface.id()), window_id, app_id, name, why: verdict(&facts) }
    }

    /// The surface's own entity (a window, popup or subsurface), else its parent's, else the
    /// layer or lock surface it belongs to.
    fn inhibitor_owner(&self, surface: &WlSurface) -> Owner {
        let mut current = surface.clone();
        for _ in 0..8 {
            let id = current.id();
            if let Some((entity, _)) = self.world.query::<&WaylandSurface>().iter().find(|(_, s)| s.id == id) {
                return Owner::Window(entity);
            }
            if self.lock_surfaces().contains(&current) {
                return Owner::Lock;
            }
            if self.outputs.iter().any(|o| layer_map_for_output(&o.output).layer_for_surface(&current, WindowSurfaceType::ALL).is_some()) {
                return Owner::Layer;
            }
            let next = smithay::wayland::compositor::get_parent(&current)
                .or_else(|| self.popups.find_popup(&current).and_then(|p| find_popup_root_surface(&p).ok()));
            match next {
                Some(parent) if parent != current => current = parent,
                _ => break,
            }
        }
        Owner::Unknown
    }

    /// A window over the world on every output that hides `root`'s family behind it.
    fn raised_over(&self, root: Entity) -> Option<u32> {
        if self.is_raised(root) {
            let output = self.glasses.monitor_of(root)?;
            let over = self.fullscreen_on(output).filter(|over| *over != root)?;
            return self.world.get::<&WaylandSurface>(over).ok().map(|s| s.window_id);
        }
        let mut over = None;
        for slot in self.outputs.iter() {
            let front = self.fullscreen_on(slot.name()).or_else(|| {
                self.glass_covers(slot.name()).then(|| self.glasses.shown(slot.name()).first().copied()).flatten()
            });
            over = Some(front?);
        }
        self.world.get::<&WaylandSurface>(over?).ok().map(|s| s.window_id)
    }

    pub(crate) fn app_name(&mut self, app_id: &str) -> String {
        if app_id.is_empty() {
            return "an app".to_string();
        }
        if let Some(name) = self.idle_holds.names.get(app_id) {
            return name.clone();
        }
        let locale = spatil_services::apps::locale();
        let name = spatil_services::apps::find(app_id, locale.as_deref())
            .and_then(|e| e.name)
            .unwrap_or_else(|| app_id.to_string());
        self.idle_holds.names.insert(app_id.to_string(), name.clone());
        name
    }

    pub fn idle_inhibitors_report(&self) -> serde_json::Value {
        let inhibitors: Vec<serde_json::Value> = self
            .idle_holds
            .report
            .iter()
            .map(|r| {
                serde_json::json!({
                    "surface": r.surface,
                    "window_id": r.window_id,
                    "app_id": r.app_id,
                    "name": r.name,
                    "counting": r.why == Why::Visible,
                    "why": r.why.as_str(),
                    "behind": match r.why { Why::Behind(id) => Some(id), _ => None },
                })
            })
            .collect();
        serde_json::json!({
            "held": self.idle_held(),
            "keep_awake": self.shell.card.keep_awake,
            "kept_by": self.shell.kept_by,
            "inhibitors": inhibitors,
        })
    }
}

#[derive(Debug, Default)]
pub struct IdlePolicy {
    pub machine: Machine,
    /// The policy's clock starts here when a hold ended after the last input.
    released_at: Option<Instant>,
    held: bool,
    locked_at: Option<Instant>,
    /// The backlight's raw level before the dim, for undim.
    pre_dim: Option<u32>,
    /// Input is waiting for the policy (handled once, from an idle callback).
    input_pending: bool,
    /// Nested rules already logged once.
    told: Vec<&'static str>,
    /// The dim overlay's and the step back's eased weight, 0..1.
    pub dim: f32,
    dim_velocity: f32,
}

pub fn init_idle_policy(state: &mut SpatilState) {
    let inserted = state.loop_handle.insert_source(Timer::from_duration(POLICY_EVERY), |_, _, state: &mut SpatilState| {
        // Frames do this too, but a still screen has none.
        state.tick_session_lock();
        state.tick_idle_holds();
        state.watch_starting_locker();
        state.run_idle_policy();
        TimeoutAction::ToDuration(POLICY_EVERY)
    });
    if let Err(err) = inserted {
        tracing::warn!("could not start the idle policy timer: {err}");
    }
}

fn plan(config: &spatil_config::IdleConfig) -> Plan {
    Plan {
        dim: config.dim_after,
        lock: config.lock_after,
        screen_off: config.screen_off_after,
        suspend_ac: config.suspend_after,
        suspend_battery: config.suspend_on_battery_after,
        locked_screen_off: config.locked_screen_off_after,
    }
}

impl SpatilState {
    pub(crate) fn nested(&self) -> bool {
        !crate::backend::real_session()
    }

    /// Off nested unless `[debug] nested_idle`; the protocols run regardless.
    pub fn idle_policy_on(&self) -> bool {
        !self.nested() || self.config.debug.nested_idle
    }

    fn tell_once(&mut self, key: &'static str, line: &str) {
        if !self.idle_policy.told.contains(&key) {
            self.idle_policy.told.push(key);
            tracing::info!("{line}");
        }
    }

    /// From `note_input`: the policy sees it once this dispatch is over, after any brightness
    /// key in it has run.
    pub fn idle_input(&mut self) {
        if self.idle_policy.input_pending || self.idle_policy.machine.at_rest() {
            return;
        }
        self.idle_policy.input_pending = true;
        self.loop_handle.insert_idle(|state| {
            state.idle_policy.input_pending = false;
            // Input that didn't wake the screen (a lone release) leaves the stages as they are.
            if state.screen_off() {
                return;
            }
            let away = state.in_background();
            let before = state.idle_policy.machine.stage();
            let machine = &mut state.idle_policy.machine;
            let acts = if away { machine.input_in_background() } else { machine.input() };
            state.apply_idle(before, acts);
        });
    }

    /// The user set the brightness: if it is dimmed, theirs is the level undim keeps.
    pub fn idle_brightness_changed(&mut self) {
        self.idle_policy.machine.brightness_changed();
        self.idle_policy.pre_dim = None;
    }

    fn stage_facts(&mut self) -> StageFacts {
        let now = Instant::now();
        let in_background = self.in_background();
        // No window of ours is in view there, so only your own wish holds the lock off.
        let held = if in_background { self.shell.card.keep_awake } else { self.idle_held() };
        if self.idle_policy.held && !held {
            self.idle_policy.released_at = Some(now);
        }
        self.idle_policy.held = held;
        let locked = self.session_locked();
        match (locked, self.idle_policy.locked_at) {
            (true, None) => self.idle_policy.locked_at = Some(now),
            (false, Some(_)) => self.idle_policy.locked_at = None,
            _ => {}
        }
        let since = match self.idle_policy.released_at {
            Some(released) if released > self.last_input => released,
            _ => self.last_input,
        };
        StageFacts {
            idle_s: now.duration_since(since).as_secs_f64(),
            on_battery: self.battery_status.is_some() && self.power.charge == spatil_services::power_profiles::Charge::Discharging,
            locked,
            locked_for_s: self.idle_policy.locked_at.map_or(0.0, |at| now.duration_since(at).as_secs_f64()),
            held,
            keep_awake: self.shell.card.keep_awake,
            in_background,
        }
    }

    pub fn run_idle_policy(&mut self) {
        if !self.idle_policy_on() {
            self.tell_once("policy", "nested: the idle stages are off ([debug] nested_idle = true runs them)");
            return;
        }
        let facts = self.stage_facts();
        let before = self.idle_policy.machine.stage();
        let acts = self.idle_policy.machine.tick(&plan(&self.config.idle), &facts);
        self.apply_idle(before, acts);
        let counted = self.shell.idle_countdown.is_some();
        let now_ms = self.start_time.elapsed().as_secs_f64() * 1000.0;
        self.shell.idle_countdown = self
            .idle_policy
            .machine
            .countdown(&plan(&self.config.idle), &facts)
            .map(|c| spatil_shell::idle::IdleCountdown {
                next: match c.next {
                    Stage::ScreenOff => IdleNext::ScreenOff,
                    Stage::Suspend => IdleNext::Sleep,
                    Stage::Dim | Stage::Lock => IdleNext::Lock,
                },
                ends_ms: now_ms + c.left_s * 1000.0,
                length_ms: c.length_s * 1000.0,
            });
        if self.shell.idle_countdown.is_some() != counted {
            self.wake("the idle countdown");
        }
    }

    fn apply_idle(&mut self, before: Option<Stage>, acts: Vec<Act>) {
        if !acts.is_empty() {
            self.wake("the idle stages");
        }
        for act in acts {
            tracing::info!("idle: {act:?}");
            match act {
                Act::Dim => self.idle_dim(),
                Act::Undim { restore } => self.idle_undim(restore),
                Act::Lock => self.lock_session(),
                Act::ScreenOff => self.set_output_power(false, PowerCause::Idle),
                Act::ScreenOn => self.set_output_power(true, PowerCause::Idle),
                Act::Suspend => {
                    if self.nested() {
                        self.tell_once("suspend", "nested: suspend skipped (logind is dry-run)");
                    }
                    self.session_command(crate::shell::session::SessionCommand::Sleep);
                }
                Act::IdleHint(idle) if self.nested() => {
                    let _ = idle;
                    self.tell_once("hint", "nested: not setting the session's IdleHint");
                }
                Act::IdleHint(idle) => self.logind_send(spatil_services::logind::LogindRequest::IdleHint(idle)),
            }
        }
        if self.idle_policy.machine.stage() != before {
            self.shell.idle_countdown = None;
            let event = spatil_ipc::SpatilEvent::with_data("idle", self.idle_report());
            self.broadcast_event(&event);
        }
    }

    fn idle_dim(&mut self) {
        for slot in self.outputs.iter_mut() {
            slot.idle_dimmed = true;
        }
        self.shell_do(|f| {
            f.close_menu();
            if f.orb_expanded() {
                f.close_orb();
            }
        });
        if self.nested() {
            self.tell_once("backlight", "nested: the backlight is left alone; the dim is the overlay only");
            return;
        }
        let dim_to = self.config.idle.dim_to.clamp(0.0, 1.0);
        if let Some(backlight) = self.backlight.as_mut().filter(|b| b.is_live()) {
            let before = backlight.current;
            let target = ((before as f32 * dim_to).round() as u32).max(1);
            self.idle_policy.pre_dim = Some(before);
            backlight.ease_to_raw(target, spatil_services::backlight::EASE_MS);
        }
    }

    fn idle_undim(&mut self, restore: bool) {
        for slot in self.outputs.iter_mut() {
            slot.idle_dimmed = false;
        }
        let pre_dim = self.idle_policy.pre_dim.take();
        if let (true, Some(raw), Some(backlight)) = (restore, pre_dim, self.backlight.as_mut()) {
            backlight.ease_to_raw(raw, spatil_services::backlight::EASE_MS);
        }
    }

    pub fn idle_dimmed(&self) -> bool {
        self.outputs.iter().any(|o| o.idle_dimmed) && !self.session_locked()
    }

    /// Once a frame: the dim's weight on the `[animation]` spring, for the overlay and the
    /// camera's step back.
    pub fn tick_idle_dim(&mut self, dt_ms: f32) -> Next {
        let target = self.idle_dimmed() as u8 as f32;
        let (value, velocity, moves) = spatil_world::spring::spring_to(
            self.idle_policy.dim,
            self.idle_policy.dim_velocity,
            target,
            self.config.animation.spring_stiffness,
            self.config.animation.spring_damping,
            dt_ms / 1000.0,
            spatil_hud::motion::UNSEEN,
        );
        self.idle_policy.dim = value.clamp(0.0, 1.0);
        self.idle_policy.dim_velocity = velocity;
        self.wgpu_state.idle_dim = self.idle_policy.dim;
        Next::moving(moves)
    }

    /// The fixture's dim: dimmed with this countdown (of a 30s dim), or none and the dim gone at once.
    #[cfg(feature = "design-fixture")]
    pub fn fixture_idle(&mut self, countdown: Option<(IdleNext, f64)>) {
        for slot in self.outputs.iter_mut() {
            slot.idle_dimmed = countdown.is_some();
        }
        if countdown.is_some() {
            self.shell.card.keep_awake = false;
        } else {
            self.idle_policy.dim = 0.0;
            self.idle_policy.dim_velocity = 0.0;
            self.wgpu_state.idle_dim = 0.0;
        }
        let now_ms = self.start_time.elapsed().as_secs_f64() * 1000.0;
        self.shell.idle_countdown = countdown.map(|(next, left_s)| spatil_shell::idle::IdleCountdown {
            next,
            ends_ms: now_ms + left_s * 1000.0,
            length_ms: 30_000.0,
        });
    }

    pub fn idle_report(&mut self) -> serde_json::Value {
        let policy = match self.idle_policy_on() {
            true if self.in_background() => "lock only (another desktop is in front)",
            true => "on",
            false => "off (nested)",
        };
        let facts = self.stage_facts();
        let plan = plan(&self.config.idle);
        let machine = &self.idle_policy.machine;
        let next = machine.next(&plan, &facts).map(|(stage, at)| {
            serde_json::json!({ "stage": stage.as_str(), "at_s": at, "in_s": (at - facts.idle_s).max(0.0) })
        });
        let countdown = machine.countdown(&plan, &facts).map(|c| {
            serde_json::json!({ "next": c.next.as_str(), "left_s": c.left_s, "text": spatil_shell::idle::mss(c.left_s), "level": c.level() })
        });
        serde_json::json!({
            "policy": policy,
            "idle_s": facts.idle_s,
            "input_idle_s": self.last_input.elapsed().as_secs_f64(),
            "stage": machine.stage().map(Stage::as_str),
            "reached": spatil_services::idle::ORDER.iter().filter(|s| machine.has(**s)).map(|s| s.as_str()).collect::<Vec<_>>(),
            "next": next,
            "countdown": countdown,
            "on_battery": facts.on_battery,
            "locked": facts.locked,
            "in_background": facts.in_background,
            "inhibited": facts.held,
            "holds": self.idle_inhibitors_report(),
            "outputs": self.outputs.iter().map(|o| serde_json::json!({
                "name": o.name(),
                "dimmed": o.idle_dimmed,
                "powered": o.power.on,
            })).collect::<Vec<_>>(),
            "dim": self.idle_policy.dim,
            "step_back": 1.0 + crate::renderer::camera::IDLE_STEP_BACK * self.idle_policy.dim,
        })
    }
}

#[cfg(test)]
#[path = "../tests/shell/idle.rs"]
mod tests;
