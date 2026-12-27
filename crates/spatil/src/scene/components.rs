use std::time::Instant;

use cgmath::{Matrix4, Quaternion, Vector3, SquareMatrix, Zero, One};
use hecs::Entity;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use spatil_config::SceneMode;
use spatil_world::body::Place;

use crate::scene::animation::AnimSnapshot;

pub struct Transform {
    pub translation: Vector3<f32>,
    pub rotation: Quaternion<f32>,
    pub scale: Vector3<f32>,
    pub opacity: f32,
    pub world_matrix: Matrix4<f32>,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            translation: Vector3::zero(),
            rotation: Quaternion::one(),
            scale: Vector3::new(1.0, 1.0, 1.0),
            opacity: 1.0,
            world_matrix: Matrix4::identity(),
        }
    }
}

/// World units per second.
pub struct Velocity {
    pub linear: Vector3<f32>,
}

impl Velocity {
    pub fn linear(linear: Vector3<f32>) -> Self {
        Self { linear }
    }
}

pub struct Spring {
    pub anchor: Vector3<f32>,
    pub axis: Option<Vector3<f32>>,
    pub stiffness: f32,
    pub damping: f32,
}

#[derive(Default)]
pub struct Placement {
    pub strata: Option<AnimSnapshot>,
    pub aether: Option<AnimSnapshot>,
}

impl Placement {
    pub fn get(&self, mode: SceneMode) -> Option<&AnimSnapshot> {
        match mode {
            SceneMode::Strata => self.strata.as_ref(),
            SceneMode::Aether => self.aether.as_ref(),
        }
    }

    pub fn set(&mut self, mode: SceneMode, snapshot: AnimSnapshot) {
        match mode {
            SceneMode::Strata => self.strata = Some(snapshot),
            SceneMode::Aether => self.aether = Some(snapshot),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    Ambient,
    Spotlit,
    Presented,
    Fullscreen,
}

pub struct Spotlight;

/// Not shown yet: each new size places it again. A script that moves it takes this away.
pub struct Unplaced;

/// You asked for this window: an app you started, or were using, vouched for it.
pub struct Asked;

/// You left this window while it was fullscreen: switching back to it makes it fullscreen again.
pub struct SteppedOut;

/// A control application the orb opened: dismissing it closes it instead of
/// returning it to the world.
pub struct Transient;

pub struct Presentation {
    pub state: WindowState,
    pub ambient: AnimSnapshot,
    pub ambient_size: (i32, i32),
    /// The output it is raised on.
    pub output: String,
}

/// What unmaximize returns to, and where the maximized geometry is centred.
pub struct Maximized {
    pub size: (i32, i32),
    pub pose: AnimSnapshot,
    /// Where you stood; the window is fitted to the view from there.
    pub from: Place,
    /// The front of the stack: the geometry's centre for the most recent maximized window.
    pub centre: Vector3<f32>,
    pub rotation: Quaternion<f32>,
    /// Away from the eye it was fitted for; older maximized windows step back along it.
    pub back: Vector3<f32>,
}

/// Raised toward the viewer along the window's normal (the switching candidate); applied
/// to the world matrix, so the window's own springs and tweens are not fought.
pub struct Lift {
    pub amount: f32,
    pub velocity: f32,
    pub target: f32,
}

/// Sunk into depth but alive; `order` is when, for the switching order.
pub struct Minimized {
    pub pose: AnimSnapshot,
    pub order: u64,
}

pub struct WaylandSurface {
    pub surface: WlSurface,
    pub id: ObjectId,
    pub window_id: u32,
    pub visible: bool,
    pub closing: bool,
    pub committed_at: Option<Instant>,
    pub size: (u32, u32),
}

impl WaylandSurface {
    pub fn new(surface: WlSurface, window_id: u32) -> Self {
        Self {
            id: surface.id(),
            surface,
            window_id,
            visible: false,
            closing: false,
            committed_at: None,
            size: (0, 0),
        }
    }
}

pub const POPUP_WINDOW_ID: u32 = 0;

/// A surface drawn in its root window's plane: an xdg popup, or a subsurface when `sub` is set.
pub struct Popup {
    pub root: Entity,
    pub depth: u32,
    pub offset: (i32, i32),
    pub sub: Option<Sublayer>,
}

pub struct Sublayer {
    /// The toplevel or popup surface whose tree it hangs from.
    pub carrier: ObjectId,
    /// The carrier's own layer: 0 for the window, a popup's `depth + 1`.
    pub level: u32,
    /// Its place in the carrier's stack: negative below the carrier, positive above.
    pub place: i32,
}

/// Subsurface places per popup level; places past it share the outermost one.
pub const SUBLAYER_STEPS: i32 = 8;

impl Popup {
    /// A menu, or part of one, rather than a part of the window itself.
    pub fn is_menu(&self) -> bool {
        self.sub.as_ref().is_none_or(|sub| sub.level > 0)
    }

    /// Height above the root window's plane, in popup levels.
    pub fn layer(&self) -> f32 {
        match &self.sub {
            None => (self.depth + 1) as f32,
            Some(sub) => {
                let outer = SUBLAYER_STEPS - 1;
                sub.level as f32 + sub.place.clamp(-outer, outer) as f32 / SUBLAYER_STEPS as f32
            }
        }
    }
}

pub struct Parent {
    pub entity: Entity,
}

/// A dialog pulled toward a spot on its parent window (see `scene::tether`).
pub struct Tethered {
    pub parent: Entity,
    /// Centre-relative fractions of the parent's face, y up.
    pub spot: (f32, f32),
    /// 1 for a window's dialog, 2 for that dialog's dialog, and so on.
    pub level: u32,
    pub velocity: Vector3<f32>,
    /// Size multiplier while rising out of the parent; 1 once open.
    pub grow: f32,
    pub grow_velocity: f32,
}

/// The client marked this dialog modal (`xdg_dialog_v1.set_modal`).
pub struct Modal;

/// How far a parent is dimmed behind its modal dialog, 0..1.
pub struct ModalDim(pub f32);
