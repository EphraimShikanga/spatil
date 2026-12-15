//! Pointer constraints (lock and confine) and relative motion.

use cgmath::{Matrix4, SquareMatrix, Vector3, Vector4};
use smithay::desktop::{WindowSurfaceType, layer_map_for_output};
use smithay::input::pointer::{PointerHandle, RelativeMotionEvent};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::compositor::{RectangleKind, RegionAttributes};
use smithay::wayland::pointer_constraints::{PointerConstraint, PointerConstraintsHandler, with_pointer_constraint};
use smithay::{delegate_pointer_constraints, delegate_relative_pointer};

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
                && self.constraint_released_for.as_ref() != Some(&root)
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
            let (w, h) = self.screen_size();
            self.pointer_location = (at.x.clamp(0.0, w - 1.0), at.y.clamp(0.0, h - 1.0)).into();
            self.pointer_moved = true;
            self.move_hw_cursor();
        }
    }

    /// Super+Escape: lets go of the pointer until the window is focused again.
    pub fn release_pointer_constraint(&mut self) -> bool {
        let (Some(surface), Some(pointer)) = (self.pointer_constraint.clone(), self.seat.get_pointer()) else {
            return false;
        };
        self.constraint_released_for = Some(self.root_surface(&surface).id());
        self.deactivate_constraint(&surface, &pointer);
        tracing::info!("pointer constraint released");
        true
    }

    /// A window released with Super+Escape may be constrained again once refocused.
    pub fn constraint_focus_moved(&mut self, root: Option<&ObjectId>) {
        if self.constraint_released_for.as_ref() != root {
            self.constraint_released_for = None;
        }
    }

    fn placement(&self, surface: &WlSurface) -> Option<Placement> {
        if self.lock_surfaces().contains(surface) {
            let size = self.screen_size();
            return Some(Placement::Screen { origin: (0.0, 0.0).into(), size });
        }
        {
            let map = layer_map_for_output(&self.output);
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
                let (_, quad) = self.wgpu_state.quads.iter().find(|(q, _)| *q == id)?;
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

    fn screen_size(&self) -> (f64, f64) {
        (self.wgpu_state.width.max(1) as f64, self.wgpu_state.height.max(1) as f64)
    }

    fn surface_local(&self, surface: &WlSurface, at: Point<f64, Logical>) -> Option<Point<f64, Logical>> {
        match self.placement(surface)? {
            Placement::Screen { origin, .. } => Some(at - origin),
            Placement::World { model, size } => {
                let inverse = self.wgpu_state.camera.build_inverse_view_projection_matrix()?;
                screen_to_surface(model, inverse, size, self.screen_size(), at)
            }
        }
    }

    fn surface_to_screen_point(&self, surface: &WlSurface, at: Point<f64, Logical>) -> Option<Point<f64, Logical>> {
        match self.placement(surface)? {
            Placement::Screen { origin, .. } => Some(at + origin),
            Placement::World { model, size } => {
                let view_projection = self.wgpu_state.camera.build_view_projection_matrix();
                surface_to_screen(model, view_projection, size, self.screen_size(), at)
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
        let (w, h) = self.screen_size();
        let target: Point<f64, Logical> = (
            (self.pointer_location.x + delta.x).clamp(0.0, w - 1.0),
            (self.pointer_location.y + delta.y).clamp(0.0, h - 1.0),
        )
            .into();
        self.dispatch_constrained_motion(target);
        self.send_relative_motion(delta, delta_unaccel, utime);
    }

    /// An absolute position (the host's cursor, nested): frozen while locked, held inside
    /// while confined.
    pub fn dispatch_constrained_motion(&mut self, target: Point<f64, Logical>) {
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
mod tests {
    use super::*;
    use cgmath::{Deg, Point3, Quaternion, Rotation3};

    fn camera() -> (Matrix4<f32>, Matrix4<f32>) {
        let view = Matrix4::look_at_rh(Point3::new(0.3, 0.4, 3.0), Point3::new(0.0, 0.0, 0.0), Vector3::unit_y());
        let proj = cgmath::perspective(Deg(45.0), 16.0 / 9.0, 0.1, 100.0);
        let vp = proj * view;
        (vp, vp.invert().unwrap())
    }

    fn window(rotation: Quaternion<f32>) -> Matrix4<f32> {
        Matrix4::from_translation(Vector3::new(0.2, -0.1, -0.5))
            * Matrix4::from(rotation)
            * Matrix4::from_nonuniform_scale(0.8, 0.6, 1.0)
    }

    const SCREEN: (f64, f64) = (1920.0, 1080.0);
    const SURFACE: (f64, f64) = (800.0, 600.0);

    #[test]
    fn surface_points_round_trip_through_the_screen() {
        let (vp, inverse) = camera();
        let turned = Quaternion::from_angle_y(Deg(35.0)) * Quaternion::from_angle_x(Deg(-45.0));
        for rotation in [Quaternion::from_angle_y(Deg(0.0)), turned] {
            let model = window(rotation);
            for at in [(0.0, 0.0), (400.0, 300.0), (799.0, 10.0), (-120.0, 650.0)] {
                let at = Point::<f64, Logical>::from(at);
                let screen = surface_to_screen(model, vp, SURFACE, SCREEN, at).expect("in front of the camera");
                let back = screen_to_surface(model, inverse, SURFACE, SCREEN, screen).expect("meets the plane");
                assert!((back.x - at.x).abs() < 0.1 && (back.y - at.y).abs() < 0.1, "{at:?} -> {screen:?} -> {back:?}");
            }
        }
    }

    #[test]
    fn a_point_outside_the_region_clamps_to_its_nearest_edge() {
        let mut region = RegionAttributes::default();
        region.rects.push((RectangleKind::Add, Rectangle::new((100, 100).into(), (200, 100).into())));
        let inside = Point::<f64, Logical>::from((150.0, 150.0));
        assert_eq!(region_clamp(inside, Some(&region), (800, 600)), inside);
        assert_eq!(region_clamp((500.0, 150.0).into(), Some(&region), (800, 600)), (299.5, 150.0).into());
        assert_eq!(region_clamp((0.0, 0.0).into(), Some(&region), (800, 600)), (100.0, 100.0).into());
        assert_eq!(region_clamp((-5.0, 900.0).into(), None, (800, 600)), (0.0, 599.5).into());
    }

    #[test]
    fn a_turned_window_confines_to_its_projected_outline() {
        let (vp, inverse) = camera();
        let model = window(Quaternion::from_angle_y(Deg(40.0)));
        let right_edge = surface_to_screen(model, vp, SURFACE, SCREEN, (800.0, 300.0).into()).unwrap();
        let outside: Point<f64, Logical> = (right_edge.x + 200.0, right_edge.y).into();
        let local = screen_to_surface(model, inverse, SURFACE, SCREEN, outside).unwrap();
        assert!(local.x > 800.0, "{local:?}");
        let clamped = region_clamp(local, None, (800, 600));
        let on_screen = surface_to_screen(model, vp, SURFACE, SCREEN, clamped).unwrap();
        let again = screen_to_surface(model, inverse, SURFACE, SCREEN, on_screen).unwrap();
        assert!((again.x - 799.5).abs() < 0.1, "{again:?}");
        assert!((0.0..600.0).contains(&again.y), "{again:?}");
    }
}
