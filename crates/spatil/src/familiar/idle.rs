//! Idle inhibitors: which ones count, and the hold they and Keep awake put on idle.

use std::collections::HashMap;

use cgmath::{Matrix4, Vector4};
use hecs::Entity;
use smithay::desktop::{WindowSurfaceType, find_popup_root_surface, layer_map_for_output};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use crate::scene::components::{Popup, Presentation, Transform, WaylandSurface, WindowState};
use crate::state::SpatilState;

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

#[cfg(test)]
#[path = "../tests/familiar/idle.rs"]
mod tests;
