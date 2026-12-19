//! Idle: which inhibitors count, the hold on idle, and Spatil's stages (dim, lock, screen off, suspend).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use cgmath::{Matrix4, Vector4};
use hecs::Entity;
use smithay::desktop::{WindowSurfaceType, find_popup_root_surface, layer_map_for_output};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use spatil_familiar::idle::IdleNext;
use spatil_services::idle::{Act, Facts as StageFacts, Machine, Plan, Stage};

use crate::scene::components::{Popup, Presentation, Transform, WaylandSurface, WindowState};
use crate::state::SpatilState;

/// How often the stages are checked without input.
const POLICY_EVERY: Duration = Duration::from_millis(250);

/// Why an inhibitor counts, or why it doesn't.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Visible,
    Locked,
    Gone,
    Unmapped,
    Minimized,
    /// A Fullscreen or Presented window of another family has the screen.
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
            Self::Minimized => "minimized",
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
    pub minimized: bool,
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
    } else if facts.minimized {
        Why::Minimized
    } else if let Some(window) = facts.hidden_by {
        Why::Behind(window)
    } else if !facts.in_view {
        Why::OutOfView
    } else {
        Why::Visible
    }
}

/// Whether any of the unit quad `model` places (x, y in -0.5..0.5) lands inside the view
/// frustum: the quad clipped against the six clip-space planes (wgpu depth, 0..w) leaves
/// something. A quad crossing the near plane keeps its part in front.
pub fn quad_in_view(model: Matrix4<f32>, view_proj: Matrix4<f32>) -> bool {
    let to_clip = view_proj * model;
    let mut poly: Vec<Vector4<f32>> = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
        .iter()
        .map(|&(x, y)| to_clip * Vector4::new(x, y, 0.0, 1.0))
        .collect();
    let planes: [fn(&Vector4<f32>) -> f32; 6] = [
        |v| v.w - v.x,
        |v| v.w + v.x,
        |v| v.w - v.y,
        |v| v.w + v.y,
        |v| v.z,
        |v| v.w - v.z,
    ];
    for plane in planes {
        let mut out = Vec::with_capacity(poly.len() + 2);
        for (i, &a) in poly.iter().enumerate() {
            let b = poly[(i + 1) % poly.len()];
            let (da, db) = (plane(&a), plane(&b));
            if da >= 0.0 {
                out.push(a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                out.push(a + (b - a) * (da / (da - db)));
            }
        }
        poly = out;
        if poly.is_empty() {
            return false;
        }
    }
    true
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
        self.familiar.kept_by = apps;
        let held = self.idle_held();
        self.idle_notifier_state.set_is_inhibited(held);
    }

    /// An inhibitor counts, or Keep awake is on.
    pub fn idle_held(&self) -> bool {
        self.familiar.kept_awake()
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
                facts.minimized = self.is_minimized(root);
                facts.hidden_by = self.raised_over(root);
                let view_proj = self.wgpu_state.camera.build_view_projection_matrix();
                facts.in_view = self.world.get::<&Transform>(entity).is_ok_and(|t| quad_in_view(t.world_matrix, view_proj));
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
            if layer_map_for_output(&self.output).layer_for_surface(&current, WindowSurfaceType::ALL).is_some() {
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

    /// A Fullscreen or Presented window of another family, which hides `root`'s.
    fn raised_over(&self, root: Entity) -> Option<u32> {
        let raised: Vec<(Entity, u32)> = self
            .world
            .query::<(&Presentation, &WaylandSurface)>()
            .iter()
            .filter(|(_, (p, s))| matches!(p.state, WindowState::Fullscreen | WindowState::Presented) && s.visible)
            .map(|(entity, (_, s))| (entity, s.window_id))
            .collect();
        if raised.iter().any(|(entity, _)| self.family_root(*entity) == root) {
            return None;
        }
        raised.first().map(|(_, id)| *id)
    }

    fn app_name(&mut self, app_id: &str) -> String {
        if app_id.is_empty() {
            return "an app".to_string();
        }
        if let Some(name) = self.idle_holds.names.get(app_id) {
            return name.clone();
        }
        let locale = spatil_services::notifications::locale();
        let name = spatil_services::notifications::load_desktop_entry(app_id, locale.as_deref())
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
            "keep_awake": self.familiar.card.keep_awake,
            "kept_by": self.familiar.kept_by,
            "inhibitors": inhibitors,
        })
    }
}

/// One output's idle state (an array of one until there are several).
#[derive(Debug, Clone, PartialEq)]
pub struct OutputIdle {
    pub name: String,
    pub dimmed: bool,
    pub powered: bool,
}

#[derive(Debug, Default)]
pub struct IdlePolicy {
    pub machine: Machine,
    pub outputs: Vec<OutputIdle>,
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
    fn nested(&self) -> bool {
        crate::backend::select() == crate::backend::Backend::Winit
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
        if self.idle_policy.input_pending || self.idle_policy.machine.stage().is_none() {
            return;
        }
        self.idle_policy.input_pending = true;
        self.loop_handle.insert_idle(|state| {
            state.idle_policy.input_pending = false;
            let before = state.idle_policy.machine.stage();
            let acts = state.idle_policy.machine.input();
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
        let held = self.idle_held();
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
            keep_awake: self.familiar.card.keep_awake,
        }
    }

    pub fn run_idle_policy(&mut self) {
        if self.idle_policy.outputs.is_empty() {
            self.idle_policy.outputs.push(OutputIdle { name: self.output.name(), dimmed: false, powered: true });
        }
        if !self.idle_policy_on() {
            self.tell_once("policy", "nested: the idle stages are off ([debug] nested_idle = true runs them)");
            return;
        }
        let facts = self.stage_facts();
        let before = self.idle_policy.machine.stage();
        let acts = self.idle_policy.machine.tick(&plan(&self.config.idle), &facts);
        self.apply_idle(before, acts);
        self.familiar.idle_countdown = self
            .idle_policy
            .machine
            .countdown(&plan(&self.config.idle), &facts)
            .map(|c| spatil_familiar::idle::IdleCountdown {
                next: match c.next {
                    Stage::ScreenOff => IdleNext::ScreenOff,
                    Stage::Suspend => IdleNext::Sleep,
                    Stage::Dim | Stage::Lock => IdleNext::Lock,
                },
                ends_ms: self.familiar.now_ms + c.left_s * 1000.0,
                length_ms: c.length_s * 1000.0,
            });
    }

    fn apply_idle(&mut self, before: Option<Stage>, acts: Vec<Act>) {
        for act in acts {
            tracing::info!("idle: {act:?}");
            match act {
                Act::Dim => self.idle_dim(),
                Act::Undim { restore } => self.idle_undim(restore),
                Act::Lock => self.lock_session(),
                Act::ScreenOff => self.set_output_power(false),
                Act::ScreenOn => self.set_output_power(true),
                Act::Suspend => {
                    if self.nested() {
                        self.tell_once("suspend", "nested: suspend skipped (logind is dry-run)");
                    }
                    self.session_command(crate::familiar::session::SessionCommand::Sleep);
                }
                Act::IdleHint(idle) if self.nested() => {
                    let _ = idle;
                    self.tell_once("hint", "nested: not setting the session's IdleHint");
                }
                Act::IdleHint(idle) => self.logind_send(spatil_services::logind::LogindRequest::IdleHint(idle)),
            }
        }
        if self.idle_policy.machine.stage() != before {
            self.familiar.idle_countdown = None;
            let event = spatil_ipc::SpatilEvent::with_data("idle", self.idle_report());
            self.broadcast_event(&event);
        }
    }

    fn idle_dim(&mut self) {
        for output in &mut self.idle_policy.outputs {
            output.dimmed = true;
        }
        self.familiar_do(|f| {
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
        for output in &mut self.idle_policy.outputs {
            output.dimmed = false;
        }
        let pre_dim = self.idle_policy.pre_dim.take();
        if let (true, Some(raw), Some(backlight)) = (restore, pre_dim, self.backlight.as_mut()) {
            backlight.ease_to_raw(raw, spatil_services::backlight::EASE_MS);
        }
    }

    /// Screen off and on, per output. The frame goes black and the cursor away; nested, that is
    /// the whole of it.
    pub fn set_output_power(&mut self, on: bool) {
        for output in &mut self.idle_policy.outputs {
            if output.powered != on {
                output.powered = on;
                tracing::info!("output {}: screen {}", output.name, if on { "on" } else { "off" });
            }
        }
        self.wgpu_state.output_off = self.idle_policy.outputs.iter().all(|o| !o.powered);
    }

    pub fn idle_dimmed(&self) -> bool {
        self.idle_policy.outputs.iter().any(|o| o.dimmed) && !self.session_locked()
    }

    /// Once a frame: the dim's weight on the `[animation]` spring, for the overlay and the
    /// camera's step back.
    pub fn tick_idle_dim(&mut self, dt_ms: f32) {
        let target = self.idle_dimmed() as u8 as f32;
        let (value, velocity) = spatil_hud::motion::spring_step(
            self.idle_policy.dim,
            self.idle_policy.dim_velocity,
            target,
            self.config.animation.spring_stiffness,
            self.config.animation.spring_damping,
            dt_ms / 1000.0,
        );
        self.idle_policy.dim = value.clamp(0.0, 1.0);
        self.idle_policy.dim_velocity = velocity;
        self.wgpu_state.idle_dim = self.idle_policy.dim;
    }

    /// The fixture's dim: dimmed with this countdown (of a 30s dim), or none and the dim gone at once.
    #[cfg(feature = "design-fixture")]
    pub fn fixture_idle(&mut self, countdown: Option<(IdleNext, f64)>) {
        if self.idle_policy.outputs.is_empty() {
            self.idle_policy.outputs.push(OutputIdle { name: self.output.name(), dimmed: false, powered: true });
        }
        for output in &mut self.idle_policy.outputs {
            output.dimmed = countdown.is_some();
        }
        if countdown.is_some() {
            self.familiar.card.keep_awake = false;
        } else {
            self.idle_policy.dim = 0.0;
            self.idle_policy.dim_velocity = 0.0;
            self.wgpu_state.idle_dim = 0.0;
        }
        let now_ms = self.start_time.elapsed().as_secs_f64() * 1000.0;
        self.familiar.idle_countdown = countdown.map(|(next, left_s)| spatil_familiar::idle::IdleCountdown {
            next,
            ends_ms: now_ms + left_s * 1000.0,
            length_ms: 30_000.0,
        });
    }

    pub fn idle_report(&mut self) -> serde_json::Value {
        let policy = if self.idle_policy_on() { "on" } else { "off (nested)" };
        let facts = self.stage_facts();
        let plan = plan(&self.config.idle);
        let machine = &self.idle_policy.machine;
        let next = machine.next(&plan, &facts).map(|(stage, at)| {
            serde_json::json!({ "stage": stage.as_str(), "at_s": at, "in_s": (at - facts.idle_s).max(0.0) })
        });
        let countdown = machine.countdown(&plan, &facts).map(|c| {
            serde_json::json!({ "next": c.next.as_str(), "left_s": c.left_s, "text": spatil_familiar::idle::mss(c.left_s), "level": c.level() })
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
            "inhibited": facts.held,
            "holds": self.idle_inhibitors_report(),
            "outputs": self.idle_policy.outputs.iter().map(|o| serde_json::json!({
                "name": o.name, "dimmed": o.dimmed, "powered": o.powered,
            })).collect::<Vec<_>>(),
            "dim": self.idle_policy.dim,
            "step_back": 1.0 + crate::renderer::camera::IDLE_STEP_BACK * self.idle_policy.dim,
        })
    }
}

#[cfg(test)]
#[path = "../tests/familiar/idle.rs"]
mod tests;
