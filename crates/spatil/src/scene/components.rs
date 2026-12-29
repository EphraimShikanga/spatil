use std::time::Instant;

use cgmath::{Matrix4, Quaternion, Vector3, SquareMatrix, Zero, One};
use hecs::Entity;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use spatil_world::body::Pose;
use spatil_world::glass::Area;
use spatil_world::growth::{Drawn, Growth};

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
    /// The way it turns to face on the way there.
    pub facing: Option<Quaternion<f32>>,
    /// The size it goes back to on the way there.
    pub size: Option<Vector3<f32>>,
    pub stiffness: f32,
    pub damping: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    Spotlit,
    Fullscreen,
}

pub struct Spotlight;

/// Not shown yet. A script that moves it takes this away.
pub struct Unplaced;

/// You asked for this window: an app you started, or were using, vouched for it.
pub struct Asked;

/// The app picked in the drawer, by its number, that this window's token names.
pub struct PickedBy(pub u32);

/// When you were last in this window, in milliseconds since 1970.
pub struct LastUsed(pub u64);

/// You left this window while it was fullscreen: switching back to it makes it fullscreen again.
pub struct SteppedOut;

/// A control application the orb opened: dismissing it closes it instead of
/// returning it to the world.
pub struct Transient;

pub struct Presentation {
    pub state: WindowState,
    pub ambient: AnimSnapshot,
    /// The output it is raised on.
    pub output: String,
}

/// Focused: flat on an output's glass, one window pixel to one of its own, over the world.
#[derive(Debug, Clone, PartialEq)]
pub struct OnGlass {
    pub output: String,
    pub tile: Area,
}

/// Growing into its tile. It stays a while after, for an app that is still finding its size.
pub struct Opening(pub Growth);

/// Was on the glass, and stays where it was drawn until the window over it hides it.
pub struct Leaving {
    pub output: String,
    pub drawn: Drawn,
    /// Where the eye was then.
    pub from: Pose,
    pub under: Entity,
    /// 1 right under it, more further down.
    pub depth: u32,
    /// It was fullscreen, so never see-through.
    pub solid: bool,
    /// How much of it hasn't faded yet.
    pub left: f32,
}

/// Pushed aside by a window that joined or left beside it; springs back. Applied to the world
/// matrix, so the window's own springs and tweens are not fought.
pub struct Give {
    pub offset: Vector3<f32>,
    pub velocity: Vector3<f32>,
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
