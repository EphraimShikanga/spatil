//! Where the pointer's ray lands: the one answer every pointer consumer reads.

use cgmath::{EuclideanSpace, InnerSpace, Vector3};
use hecs::Entity;
use smithay::utils::{Logical, Point};
use spatil_config::SceneMode;

use crate::input::raycast::{self, Ray};
use crate::state::SpatilState;

/// A new window in front of the one under the pointer, in world units toward the eye.
const STACK_LIFT: f32 = 0.08;
/// A window opened on the floor stands this far above it.
pub const FLOOR_GAP: f32 = 0.04;
/// A floor contact past this many focal depths opens on the focal plane instead.
const FAR_FLOOR: f32 = 3.0;

/// A window opened on the Strata floor, until its first buffer gives its real height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StandsOn {
    pub floor_y: f32,
}

impl StandsOn {
    /// The centre height that puts a window `height` tall on the floor.
    pub fn centre_y(&self, height: f32) -> f32 {
        self.floor_y + height / 2.0 + FLOOR_GAP
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ContactKind {
    /// A window, popup or subsurface in the world.
    Surface(Entity),
    /// The Strata floor.
    Floor,
    /// Nothing hit: the focal plane through the look-at.
    Focal,
    /// A layer surface, Familiar's HUD or a lock surface: flat on the screen.
    Overlay,
}

#[derive(Debug, Clone, Copy)]
pub struct Contact {
    pub kind: ContactKind,
    /// The world point the ray lands on (for `Overlay`, the focal-plane point behind it).
    pub point: Vector3<f32>,
    /// The surface's normal there, toward the eye.
    pub normal: Vector3<f32>,
    /// Along the view direction, from the eye.
    pub depth: f32,
    /// Surface-local, for `Surface`.
    pub local: Option<Point<f64, Logical>>,
    pub ray: Ray,
}

impl Contact {
    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            ContactKind::Surface(_) => "surface",
            ContactKind::Floor => "floor",
            ContactKind::Focal => "focal",
            ContactKind::Overlay => "overlay",
        }
    }

    pub fn report(&self) -> serde_json::Value {
        serde_json::json!({
            "kind": self.kind_name(),
            "point": [self.point.x, self.point.y, self.point.z],
            "normal": [self.normal.x, self.normal.y, self.normal.z],
            "depth": self.depth,
            "local": self.local.map(|l| [l.x, l.y]),
        })
    }
}

/// `normal` turned to face back along `ray`.
pub fn toward_eye(normal: Vector3<f32>, ray: &Ray) -> Vector3<f32> {
    let n = normal.normalize();
    if n.dot(ray.direction) > 0.0 { -n } else { n }
}

/// Where a new window opens for `contact`: on the focal plane, just in front of a window,
/// standing on the floor (`half_height` above it), or on the focal plane when the floor
/// point is far off or the pointer is over the shell.
pub fn spawn_point(contact: &Contact, focal: Option<Vector3<f32>>, focal_depth: f32, half_height: f32) -> Vector3<f32> {
    let focal = focal.unwrap_or(contact.point);
    match contact.kind {
        ContactKind::Focal | ContactKind::Overlay => focal,
        ContactKind::Surface(_) => contact.point + contact.normal * STACK_LIFT,
        ContactKind::Floor if contact.depth > FAR_FLOOR * focal_depth.max(0.1) => focal,
        ContactKind::Floor => contact.point + Vector3::unit_y() * (half_height + FLOOR_GAP),
    }
}

impl SpatilState {
    /// What the pointer's ray at `location` lands on.
    pub fn contact_at(&self, location: Point<f64, Logical>) -> Option<Contact> {
        let ray = raycast::cursor_ray(self, location)?;
        let camera = &self.wgpu_state.eye;
        let forward = camera.forward();
        let eye = camera.eye.to_vec();
        let depth = |p: Vector3<f32>| (p - eye).dot(forward);
        let focal = ray.plane_hit(camera.target.to_vec(), -forward);
        let overlay = self.session_locked() || self.cursor.hud_hover || self.layer_surface_under(location).is_some();
        if overlay {
            let point = focal.unwrap_or(camera.target.to_vec());
            return Some(Contact { kind: ContactKind::Overlay, point, normal: -forward, depth: depth(point), local: None, ray });
        }
        if let Some(hit) = raycast::raycast_entity(self, location) {
            let normal = self
                .world
                .get::<&crate::scene::components::Transform>(hit.entity)
                .map(|t| (t.world_matrix * Vector3::unit_z().extend(0.0)).truncate())
                .unwrap_or(-forward);
            return Some(Contact {
                kind: ContactKind::Surface(hit.entity),
                point: hit.world_hit,
                normal: toward_eye(normal, &ray),
                depth: depth(hit.world_hit),
                local: Some(hit.local_point),
                ray,
            });
        }
        if self.wgpu_state.scene_mode == SceneMode::Strata {
            let floor = Vector3::new(0.0, self.wgpu_state.strata.grid_level, 0.0);
            if let Some(point) = ray.plane_hit(floor, Vector3::unit_y()) {
                return Some(Contact { kind: ContactKind::Floor, point, normal: Vector3::unit_y(), depth: depth(point), local: None, ray });
            }
        }
        let point = focal.unwrap_or(camera.target.to_vec());
        Some(Contact { kind: ContactKind::Focal, point, normal: -forward, depth: depth(point), local: None, ray })
    }

    /// The contact under the pointer now.
    pub fn pointer_contact(&self) -> Option<Contact> {
        self.contact_at(self.pointer_location)
    }

    /// Where a window opening now goes: where the pointer's ray lands (`spawn_point`), and the
    /// floor it stands on, if it opens on one.
    pub fn contact_spawn_point(&self) -> Option<(Vector3<f32>, Option<StandsOn>)> {
        let contact = self.pointer_contact()?;
        let camera = &self.wgpu_state.eye;
        let focal = contact.ray.plane_hit(camera.target.to_vec(), -camera.forward());
        let focal_depth = (camera.target - camera.eye).magnitude();
        let half_height = self.config.windows.default_height as f32 / crate::scene::WORLD_SCALE / 2.0;
        let point = spawn_point(&contact, focal, focal_depth, half_height);
        let stands = (contact.kind == ContactKind::Floor && point.y > contact.point.y).then_some(StandsOn { floor_y: contact.point.y });
        Some((point, stands))
    }

    /// What an orbit started at `location` turns around: what the pointer is on, the view's
    /// centre plane past a far floor, or `None` (the view's centre) over an overlay.
    pub fn orbit_pivot(&self, location: Point<f64, Logical>) -> Option<Vector3<f32>> {
        let contact = self.contact_at(location)?;
        let camera = &self.wgpu_state.eye;
        let focal_depth = (camera.target - camera.eye).magnitude();
        match contact.kind {
            ContactKind::Overlay => None,
            ContactKind::Floor if contact.depth > FAR_FLOOR * focal_depth.max(0.1) => {
                contact.ray.plane_hit(camera.target.to_vec(), -camera.forward())
            }
            _ => Some(contact.point),
        }
    }
}

#[cfg(test)]
#[path = "../tests/input/contact.rs"]
mod tests;
