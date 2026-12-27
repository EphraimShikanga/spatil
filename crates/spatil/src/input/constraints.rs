//! Pointer constraints (lock and confine) and relative motion.

use cgmath::{Matrix4, SquareMatrix, Vector3, Vector4};
use smithay::desktop::{WindowSurfaceType, layer_map_for_output};
use smithay::input::pointer::{PointerHandle, RelativeMotionEvent};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::compositor::{RectangleKind, RegionAttributes};
use smithay::wayland::pointer_constraints::{PointerConstraint, PointerConstraintsHandler, with_pointer_constraint};
use smithay::{delegate_pointer_constraints, delegate_relative_pointer};

use crate::renderer::SurfaceQuad;
use crate::scene::components::{Transform, WaylandSurface};
use crate::state::SpatilState;

#[derive(Debug, Clone)]
enum Active {
    Locked,
    Confined(Option<RegionAttributes>),
}

/// How a surface sits on screen: a quad in the world, or a rectangle of the HUD.
enum Placement {
    World { model: Matrix4<f32>, size: (f64, f64) },
    Screen { origin: Point<f64, Logical>, size: (f64, f64) },
}

/// Where a screen point lands on a quad's plane, in surface coordinates (y down), inside the
/// quad or not.
pub fn screen_to_surface(
    model: Matrix4<f32>,
    inverse_view_projection: Matrix4<f32>,
    surface: (f64, f64),
    screen: (f64, f64),
    at: Point<f64, Logical>,
) -> Option<Point<f64, Logical>> {
    let inverse_model = model.invert()?;
    let ndc_x = (at.x / screen.0 * 2.0 - 1.0) as f32;
    let ndc_y = (1.0 - at.y / screen.1 * 2.0) as f32;
    let unproject = |z: f32| {
        let p = inverse_view_projection * Vector4::new(ndc_x, ndc_y, z, 1.0);
        (p.w.abs() > 1e-6).then(|| p.truncate() / p.w)
    };
    let (near, far) = (unproject(0.0)?, unproject(1.0)?);
    let origin = (inverse_model * near.extend(1.0)).truncate();
    let direction = (inverse_model * (far - near).extend(0.0)).truncate();
    if direction.z.abs() < 1e-9 {
        return None;
    }
    let hit = origin + direction * (-origin.z / direction.z);
    Some(((hit.x as f64 + 0.5) * surface.0, (0.5 - hit.y as f64) * surface.1).into())
}

/// Where a surface point (y down) shows on screen.
pub fn surface_to_screen(
    model: Matrix4<f32>,
    view_projection: Matrix4<f32>,
    surface: (f64, f64),
    screen: (f64, f64),
    at: Point<f64, Logical>,
) -> Option<Point<f64, Logical>> {
    let local = Vector3::new(
        (at.x / surface.0.max(1.0) - 0.5) as f32,
        (0.5 - at.y / surface.1.max(1.0)) as f32,
        0.0,
    );
    let clip = view_projection * model * local.extend(1.0);
    if clip.w <= 1e-6 {
        return None;
    }
    let (x, y) = ((clip.x / clip.w) as f64, (clip.y / clip.w) as f64);
    Some((((x + 1.0) / 2.0) * screen.0, ((1.0 - y) / 2.0) * screen.1).into())
}

/// The point itself if the region holds it, else the nearest point of the nearest added
/// rectangle. No region means the whole surface.
pub fn region_clamp(
    at: Point<f64, Logical>,
    region: Option<&RegionAttributes>,
    surface: (i32, i32),
) -> Point<f64, Logical> {
    let rects: Vec<Rectangle<i32, Logical>> = match region {
        Some(region) => {
            if region.contains(at.to_i32_floor()) {
                return at;
            }
            region
                .rects
                .iter()
                .filter(|(kind, _)| matches!(kind, RectangleKind::Add))
                .map(|(_, rect)| *rect)
                .collect()
        }
        None => vec![Rectangle::from_size(surface.into())],
    };
    rects
        .iter()
        .filter(|r| r.size.w > 0 && r.size.h > 0)
        .map(|r| {
            // Half a pixel in from the far edges, so the clamped point floors inside.
            let x = at.x.clamp(r.loc.x as f64, (r.loc.x + r.size.w) as f64 - 0.5);
            let y = at.y.clamp(r.loc.y as f64, (r.loc.y + r.size.h) as f64 - 0.5);
            Point::<f64, Logical>::from((x, y))
        })
        .min_by(|a, b| {
            let da = (a.x - at.x).powi(2) + (a.y - at.y).powi(2);
            let db = (b.x - at.x).powi(2) + (b.y - at.y).powi(2);
            da.total_cmp(&db)
        })
        .unwrap_or(at)
}

impl SpatilState {
    fn active_constraint(&self) -> Option<(WlSurface, Active)> {
        let surface = self.pointer_constraint.clone()?;
        let pointer = self.seat.get_pointer()?;
        let active = with_pointer_constraint(&surface, &pointer, |constraint| {
            let constraint = constraint.filter(|c| c.is_active())?;
            Some(match &*constraint {
                PointerConstraint::Locked(_) => Active::Locked,
                PointerConstraint::Confined(confined) => Active::Confined(confined.region().cloned()),
            })
        })?;
        Some((surface, active))
    }

    pub fn pointer_locked(&self) -> bool {
        matches!(self.active_constraint(), Some((_, Active::Locked)))
    }

    /// A constraint holds only while its surface has the pointer and its window the keyboard;
    /// while the session is locked, only a lock surface's.
    pub fn refresh_pointer_constraint(&mut self) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let candidate = pointer.current_focus().filter(|surface| {
            let root = self.root_surface(surface).id();
            self.wgpu_state.focused_surface.as_ref() == Some(&root)
                && self.escaped.as_ref() != Some(&root)
                && (!self.session_locked() || self.lock_surfaces().contains(surface))
        });
        if let Some(current) = self.pointer_constraint.clone()
            && Some(&current) != candidate.as_ref()
        {
            self.deactivate_constraint(&current, &pointer);
        }
        let Some(surface) = candidate else {
            return;
        };
        let local = self.surface_local(&surface, self.pointer_location);
        let active = with_pointer_constraint(&surface, &pointer, |constraint| {
            let Some(constraint) = constraint else {
                return false;
            };
            let inside = match (constraint.region(), local) {
                (Some(region), Some(local)) => region.contains(local.to_i32_floor()),
                _ => true,
            };
            if inside && !constraint.is_active() {
                constraint.activate();
            }
            constraint.is_active()
        });
        if active {
            self.pointer_constraint = Some(surface);
        }
    }

    fn deactivate_constraint(&mut self, surface: &WlSurface, pointer: &PointerHandle<SpatilState>) {
        self.pointer_constraint = None;
        let hint = with_pointer_constraint(surface, pointer, |constraint| {
            let constraint = constraint?;
            let hint = match &*constraint {
                PointerConstraint::Locked(locked) => locked.cursor_position_hint(),
                PointerConstraint::Confined(_) => None,
            };
            if constraint.is_active() {
                constraint.deactivate();
            }
            hint
        });
        // The pointer stayed put under the lock; the client says where it thinks it is.
        if let Some(hint) = hint
            && let Some(at) = self.surface_to_screen_point(surface, hint)
        {
            self.pointer_location = self.outputs.clamp(at);
            self.pointer_moved = true;
            self.move_hw_cursor();
        }
    }

    pub fn release_pointer_constraint(&mut self) {
        if let (Some(surface), Some(pointer)) = (self.pointer_constraint.clone(), self.seat.get_pointer()) {
            self.deactivate_constraint(&surface, &pointer);
            tracing::info!("pointer constraint released");
        }
    }

    fn placement(&self, surface: &WlSurface) -> Option<Placement> {
        if let Some(slot) = self.outputs.iter().find(|o| o.lock.surface.as_ref().is_some_and(|l| l.wl_surface() == surface)) {
            return Some(Placement::Screen { origin: slot.position.to_f64(), size: slot.size() });
        }
        if let Some(output) = self.primary_output() {
            let map = layer_map_for_output(&output);
            if let Some(layer) = map.layer_for_surface(surface, WindowSurfaceType::ALL)
                && let Some(geometry) = map.layer_geometry(layer)
            {
                let size = (geometry.size.w as f64, geometry.size.h as f64);
                return Some(Placement::Screen { origin: geometry.loc.to_f64(), size });
            }
        }
        let id = surface.id();
        let mut query = self.world.query::<(&Transform, &WaylandSurface)>();
        let (_, (transform, wayland)) = query.iter().find(|(_, (_, s))| s.id == id)?;
        let size = match wayland.size {
            (0, _) | (_, 0) => {
                let (_, SurfaceQuad { quad, .. }) = self.wgpu_state.quads.iter().find(|(q, _)| *q == id)?;
                (quad.width as f64, quad.height as f64)
            }
            (w, h) => (w as f64, h as f64),
        };
        Some(Placement::World { model: transform.world_matrix, size })
    }

    fn surface_size(&self, surface: &WlSurface) -> Option<(f64, f64)> {
        match self.placement(surface)? {
            Placement::World { size, .. } | Placement::Screen { size, .. } => Some(size),
        }
    }

    fn surface_local(&self, surface: &WlSurface, at: Point<f64, Logical>) -> Option<Point<f64, Logical>> {
        match self.placement(surface)? {
            Placement::Screen { origin, .. } => Some(at - origin),
            Placement::World { model, size } => {
                let slot = self.outputs.at(at)?;
                let inverse = slot.camera.build_inverse_view_projection_matrix()?;
                screen_to_surface(model, inverse, size, slot.size(), slot.local(at))
            }
        }
    }

    pub(crate) fn surface_to_screen_point(&self, surface: &WlSurface, at: Point<f64, Logical>) -> Option<Point<f64, Logical>> {
        match self.placement(surface)? {
            Placement::Screen { origin, .. } => Some(at + origin),
            Placement::World { model, size } => {
                let slot = self.outputs.at(self.pointer_location)?;
                let view_projection = slot.camera.build_view_projection_matrix();
                surface_to_screen(model, view_projection, size, slot.size(), at).map(|p| p + slot.position.to_f64())
            }
        }
    }

    fn confine(&self, surface: &WlSurface, region: Option<&RegionAttributes>, at: Point<f64, Logical>) -> Point<f64, Logical> {
        let (Some(size), Some(local)) = (self.surface_size(surface), self.surface_local(surface, at)) else {
            return self.pointer_location;
        };
        let clamped = region_clamp(local, region, (size.0 as i32, size.1 as i32));
        if clamped == local {
            return at;
        }
        self.surface_to_screen_point(surface, clamped).unwrap_or(self.pointer_location)
    }

    /// Device motion from libinput: moves the pointer unless a lock holds it, keeps it inside
    /// an active confinement, and reports the raw delta to relative-pointer clients.
    pub fn dispatch_pointer_motion_relative(
        &mut self,
        delta: Point<f64, Logical>,
        delta_unaccel: Point<f64, Logical>,
        utime: u64,
    ) {
        if self.wake_gate(crate::input::wake::WakeInput::Motion) {
            return;
        }
        if self.travel_motion(delta, None) {
            return;
        }
        let target = self.outputs.clamp(self.pointer_location + self.even_pointer_delta(delta));
        self.constrain_motion(target);
        self.send_relative_motion(delta, delta_unaccel, utime);
    }

    /// An absolute position (the host's cursor, nested): frozen while locked, held inside
    /// while confined.
    pub fn dispatch_constrained_motion(&mut self, target: Point<f64, Logical>) {
        if self.wake_gate(crate::input::wake::WakeInput::Motion) {
            return;
        }
        if !self.travel_motion(self.travel_delta(target), Some(target)) {
            self.constrain_motion(target);
        }
    }

    fn constrain_motion(&mut self, target: Point<f64, Logical>) {
        self.cursor.touched = false;
        match self.active_constraint() {
            Some((_, Active::Locked)) => self.note_input(),
            Some((surface, Active::Confined(region))) => {
                let at = self.confine(&surface, region.as_ref(), target);
                self.dispatch_pointer_motion_absolute(at.x, at.y);
            }
            None => self.dispatch_pointer_motion_absolute(target.x, target.y),
        }
    }

    pub fn send_relative_motion(&mut self, delta: Point<f64, Logical>, delta_unaccel: Point<f64, Logical>, utime: u64) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        if pointer.current_focus().is_none() {
            return;
        }
        pointer.relative_motion(self, None, &RelativeMotionEvent { delta, delta_unaccel, utime });
        pointer.frame(self);
    }
}

impl PointerConstraintsHandler for SpatilState {
    fn new_constraint(&mut self, _surface: &WlSurface, _pointer: &PointerHandle<Self>) {
        self.refresh_pointer_constraint();
    }

    // Read back from the lock itself when it ends.
    fn cursor_position_hint(&mut self, _surface: &WlSurface, _pointer: &PointerHandle<Self>, _location: Point<f64, Logical>) {}
}

delegate_pointer_constraints!(SpatilState);
delegate_relative_pointer!(SpatilState);

#[cfg(test)]
#[path = "../tests/input/constraints.rs"]
mod tests;
