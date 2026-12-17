//! Interactive resize on the window's own plane, anchored at the opposite edge.

use cgmath::{InnerSpace, Quaternion, Vector3};
use hecs::Entity;
use smithay::input::pointer::CursorIcon;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::{self, ResizeEdge};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Serial, Size};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::{SurfaceCachedState, ToplevelSurface};

use crate::input::raycast::{self, Ray};
use crate::scene::animation::Tween;
use crate::scene::components::{Billboard, Spring, Transform, Velocity, WaylandSurface};
use crate::state::SpatilState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edges {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

impl Edges {
    pub fn from_xdg(edge: ResizeEdge) -> Option<Self> {
        let (left, right, top, bottom) = match edge {
            ResizeEdge::Top => (false, false, true, false),
            ResizeEdge::Bottom => (false, false, false, true),
            ResizeEdge::Left => (true, false, false, false),
            ResizeEdge::Right => (false, true, false, false),
            ResizeEdge::TopLeft => (true, false, true, false),
            ResizeEdge::TopRight => (false, true, true, false),
            ResizeEdge::BottomLeft => (true, false, false, true),
            ResizeEdge::BottomRight => (false, true, false, true),
            _ => return None,
        };
        Some(Self { left, right, top, bottom })
    }

    pub fn cursor(self) -> CursorIcon {
        match (self.left, self.right, self.top, self.bottom) {
            (true, _, true, _) => CursorIcon::NwResize,
            (_, true, true, _) => CursorIcon::NeResize,
            (true, _, _, true) => CursorIcon::SwResize,
            (_, true, _, true) => CursorIcon::SeResize,
            (true, ..) => CursorIcon::WResize,
            (_, true, ..) => CursorIcon::EResize,
            (_, _, true, _) => CursorIcon::NResize,
            _ => CursorIcon::SResize,
        }
    }
}

/// A window's quad as a plane: buffer pixels map to world through its rotation and scale.
#[derive(Debug, Clone, Copy)]
pub struct WindowPlane {
    pub rotation: Quaternion<f32>,
    /// World units per buffer pixel, per local axis.
    pub units_per_px: (f32, f32),
}

impl WindowPlane {
    pub fn normal(&self) -> Vector3<f32> {
        self.rotation * Vector3::unit_z()
    }

    pub fn hit(&self, centre: Vector3<f32>, ray: &Ray) -> Option<Vector3<f32>> {
        ray.plane_hit(centre, self.normal())
    }

    /// World travel from `from` to `to`, in pixels along the window's own X (right) and Y (up).
    pub fn pixel_delta(&self, from: Vector3<f32>, to: Vector3<f32>) -> (f32, f32) {
        let d = to - from;
        let right = self.rotation * Vector3::unit_x();
        let up = self.rotation * Vector3::unit_y();
        (d.dot(right) / self.units_per_px.0, d.dot(up) / self.units_per_px.1)
    }

    fn offset(&self, buffer: (f32, f32), px: (f32, f32)) -> Vector3<f32> {
        let local = Vector3::new(
            (px.0 - buffer.0 / 2.0) * self.units_per_px.0,
            (buffer.1 / 2.0 - px.1) * self.units_per_px.1,
            0.0,
        );
        self.rotation * local
    }

    /// World position of buffer pixel `px` (y down) on a window centred at `centre`.
    pub fn point(&self, centre: Vector3<f32>, buffer: (f32, f32), px: (f32, f32)) -> Vector3<f32> {
        centre + self.offset(buffer, px)
    }

    /// The centre that puts buffer pixel `px` at `world`.
    pub fn centre_for(&self, world: Vector3<f32>, buffer: (f32, f32), px: (f32, f32)) -> Vector3<f32> {
        world - self.offset(buffer, px)
    }
}

/// The new geometry size for a drag of `delta` pixels (local X right, Y up).
pub fn resized(
    start: (i32, i32),
    edges: Edges,
    delta: (f32, f32),
    min: (i32, i32),
    max: (i32, i32),
) -> (i32, i32) {
    let dx = delta.0.round() as i32;
    let dy = delta.1.round() as i32;
    let mut w = start.0;
    let mut h = start.1;
    if edges.right {
        w += dx;
    } else if edges.left {
        w -= dx;
    }
    if edges.top {
        h += dy;
    } else if edges.bottom {
        h -= dy;
    }
    let clamp = |v: i32, lo: i32, hi: i32| {
        let v = if hi > 0 { v.min(hi) } else { v };
        v.max(lo.max(1))
    };
    (clamp(w, min.0, max.0), clamp(h, min.1, max.1))
}

/// The buffer pixel opposite the grabbed edges: the point that must not move.
pub fn anchor_px(edges: Edges, geometry: Rectangle<i32, Logical>) -> (f32, f32) {
    let x = if edges.left { geometry.loc.x + geometry.size.w } else { geometry.loc.x };
    let y = if edges.top { geometry.loc.y + geometry.size.h } else { geometry.loc.y };
    (x as f32, y as f32)
}

pub fn window_geometry(surface: &WlSurface, buffer: (u32, u32)) -> Rectangle<i32, Logical> {
    with_states(surface, |states| {
        states.cached_state.get::<SurfaceCachedState>().current().geometry
    })
    .filter(|g| g.size.w > 0 && g.size.h > 0)
    .unwrap_or_else(|| Rectangle::from_size(Size::from((buffer.0 as i32, buffer.1 as i32))))
}

fn size_limits(surface: &WlSurface) -> ((i32, i32), (i32, i32)) {
    with_states(surface, |states| {
        let mut cached = states.cached_state.get::<SurfaceCachedState>();
        let current = cached.current();
        (
            (current.min_size.w, current.min_size.h),
            (current.max_size.w, current.max_size.h),
        )
    })
}

pub struct Resize {
    pub entity: Entity,
    pub surface_id: ObjectId,
    toplevel: ToplevelSurface,
    pub edges: Edges,
    plane: WindowPlane,
    plane_centre: Vector3<f32>,
    start_hit: Vector3<f32>,
    start_size: (i32, i32),
    anchor: Vector3<f32>,
    wanted: (i32, i32),
    sent: (i32, i32),
    unacked: Option<Serial>,
    pub released: bool,
    billboard: bool,
}

impl SpatilState {
    pub fn begin_client_resize(
        &mut self,
        toplevel: &ToplevelSurface,
        entity: Entity,
        edges: Edges,
        cursor: Point<f64, Logical>,
    ) -> bool {
        let Ok((centre, rotation, scale)) =
            self.world.get::<&Transform>(entity).map(|t| (t.translation, t.rotation, t.scale))
        else {
            return false;
        };
        let buffer = self.world.get::<&WaylandSurface>(entity).map(|s| s.size).unwrap_or((0, 0));
        if buffer.0 == 0 || buffer.1 == 0 {
            return false;
        }
        let plane = WindowPlane {
            rotation,
            units_per_px: (scale.x / buffer.0 as f32, scale.y / buffer.1 as f32),
        };
        let Some(start_hit) = raycast::cursor_ray(self, cursor).and_then(|ray| plane.hit(centre, &ray))
        else {
            return false;
        };
        let geometry = window_geometry(toplevel.wl_surface(), buffer);
        let start_size = (geometry.size.w, geometry.size.h);
        let bufferf = (buffer.0 as f32, buffer.1 as f32);
        let anchor = plane.point(centre, bufferf, anchor_px(edges, geometry));

        self.world.remove_one::<Velocity>(entity).ok();
        self.world.remove_one::<Spring>(entity).ok();
        // The plane is fixed for the grab; a billboard would turn it under the anchor.
        let billboard = self.world.remove_one::<Billboard>(entity).is_ok();
        self.resize = Some(Resize {
            entity,
            surface_id: toplevel.wl_surface().id(),
            toplevel: toplevel.clone(),
            edges,
            plane,
            plane_centre: centre,
            start_hit,
            start_size,
            anchor,
            wanted: start_size,
            sent: start_size,
            unacked: None,
            released: false,
            billboard,
        });
        self.focus_entity(entity);
        true
    }

    pub fn update_resize(&mut self, cursor: Point<f64, Logical>) -> bool {
        let Some(resize) = self.resize.as_ref().filter(|r| !r.released) else {
            return false;
        };
        let (plane, centre) = (resize.plane, resize.plane_centre);
        let Some(hit) = raycast::cursor_ray(self, cursor).and_then(|ray| plane.hit(centre, &ray)) else {
            return true;
        };
        let (min, max) = size_limits(resize.toplevel.wl_surface());
        let delta = plane.pixel_delta(resize.start_hit, hit);
        let wanted = resized(resize.start_size, resize.edges, delta, min, max);
        if let Some(resize) = &mut self.resize {
            resize.wanted = wanted;
        }
        true
    }

    /// Once a frame: at most one Resizing configure, and none while one is un-acked.
    pub fn flush_resize(&mut self) {
        let Some(resize) = &mut self.resize else {
            return;
        };
        if resize.released || resize.unacked.is_some() || resize.wanted == resize.sent {
            return;
        }
        let wanted = resize.wanted;
        resize.toplevel.with_pending_state(|state| {
            state.size = Some(wanted.into());
            state.states.set(xdg_toplevel::State::Resizing);
        });
        resize.unacked = Some(resize.toplevel.send_configure());
        resize.sent = wanted;
    }

    pub fn resize_acked(&mut self, surface: &WlSurface, serial: Serial) {
        if let Some(resize) = &mut self.resize
            && resize.surface_id == surface.id()
            && resize.unacked.is_some_and(|pending| !(serial < pending))
        {
            resize.unacked = None;
        }
    }

    pub fn end_resize(&mut self) {
        let Some(resize) = self.resize.as_mut().filter(|r| !r.released) else {
            return;
        };
        resize.released = true;
        let wanted = resize.wanted;
        resize.toplevel.with_pending_state(|state| {
            state.size = Some(wanted.into());
            state.states.unset(xdg_toplevel::State::Resizing);
        });
        resize.unacked = Some(resize.toplevel.send_configure());
        resize.sent = wanted;
    }

    /// Runs on each commit of the resized window, after its quad took the new buffer size.
    pub fn anchor_resized_window(&mut self, surface_id: &ObjectId) {
        let Some(resize) = self.resize.as_ref().filter(|r| &r.surface_id == surface_id) else {
            return;
        };
        let entity = resize.entity;
        let Ok(buffer) = self.world.get::<&WaylandSurface>(entity).map(|s| s.size) else {
            self.resize = None;
            return;
        };
        let geometry = window_geometry(resize.toplevel.wl_surface(), buffer);
        let px = anchor_px(resize.edges, geometry);
        let centre = resize.plane.centre_for(resize.anchor, (buffer.0 as f32, buffer.1 as f32), px);
        if let Ok((transform, tween)) = self.world.query_one_mut::<(&mut Transform, Option<&mut Tween>)>(entity) {
            transform.translation = centre;
            if let Some(tween) = tween {
                tween.end.translation = centre;
            }
        }
        let done = resize.released && resize.unacked.is_none();
        let billboard = resize.billboard;
        if done {
            self.resize = None;
            if billboard {
                let _ = self.world.insert_one(entity, Billboard);
            }
            self.repin_dialog(entity);
            self.remember_placement(entity);
        }
    }

    pub fn drop_resize_of(&mut self, entity: Entity) {
        if self.resize.as_ref().is_some_and(|r| r.entity == entity) {
            self.resize = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cgmath::{Deg, One, Rotation3};

    const UPP: f32 = 1.0 / 1000.0;

    fn reclined() -> WindowPlane {
        WindowPlane { rotation: Quaternion::from_angle_x(Deg(-45.0)), units_per_px: (UPP, UPP) }
    }

    fn facing() -> WindowPlane {
        WindowPlane { rotation: Quaternion::one(), units_per_px: (UPP, UPP) }
    }

    fn close(a: Vector3<f32>, b: Vector3<f32>) -> bool {
        (a - b).magnitude() < 1e-5
    }

    fn ray_through(eye: Vector3<f32>, point: Vector3<f32>) -> Ray {
        Ray { origin: eye, direction: (point - eye).normalize() }
    }

    fn edges(left: bool, right: bool, top: bool, bottom: bool) -> Edges {
        Edges { left, right, top, bottom }
    }

    /// The pointer is a ray from an off-axis eye; on a reclined window its screen travel
    /// is foreshortened, but the plane delta must still be the pixels moved on the window.
    #[test]
    fn plane_delta_is_window_pixels_on_a_reclined_window_seen_off_axis() {
        for plane in [facing(), reclined()] {
            let centre = Vector3::new(0.3, -0.2, -0.5);
            let eye = Vector3::new(-0.4, 0.9, 3.0);
            let buffer = (800.0, 600.0);
            let p0 = plane.point(centre, buffer, (780.0, 590.0));
            let p1 = plane.point(centre, buffer, (900.0, 650.0));
            let h0 = plane.hit(centre, &ray_through(eye, p0)).expect("start ray hits");
            let h1 = plane.hit(centre, &ray_through(eye, p1)).expect("end ray hits");
            let (dx, dy) = plane.pixel_delta(h0, h1);
            assert!((dx - 120.0).abs() < 0.05, "dx {dx}");
            // 60 px down the buffer is 60 px down the window's own Y.
            assert!((dy + 60.0).abs() < 0.05, "dy {dy}");
        }
    }

    #[test]
    fn each_edge_grows_the_way_it_is_pulled() {
        let start = (800, 600);
        let none = (0, 0);
        // Pulled right and up by (50, 30) pixels on the window.
        let d = (50.0, 30.0);
        assert_eq!(resized(start, edges(false, true, false, false), d, none, none), (850, 600));
        assert_eq!(resized(start, edges(true, false, false, false), d, none, none), (750, 600));
        assert_eq!(resized(start, edges(false, false, true, false), d, none, none), (800, 630));
        assert_eq!(resized(start, edges(false, false, false, true), d, none, none), (800, 570));
        assert_eq!(resized(start, edges(false, true, true, false), d, none, none), (850, 630));
        assert_eq!(resized(start, edges(true, false, false, true), d, none, none), (750, 570));
        assert_eq!(resized(start, edges(true, false, true, false), d, none, none), (750, 630));
        assert_eq!(resized(start, edges(false, true, false, true), d, none, none), (850, 570));
    }

    #[test]
    fn sizes_clamp_to_the_clients_limits_and_one_pixel() {
        let e = edges(false, true, false, true);
        assert_eq!(resized((800, 600), e, (-5000.0, 5000.0), (0, 0), (0, 0)), (1, 1));
        assert_eq!(resized((800, 600), e, (-5000.0, 5000.0), (300, 200), (0, 0)), (300, 200));
        assert_eq!(resized((800, 600), e, (5000.0, -5000.0), (0, 0), (1024, 768)), (1024, 768));
        // A zero limit on one axis leaves that axis free.
        assert_eq!(resized((800, 600), e, (5000.0, -100.0), (0, 0), (0, 650)), (5800, 650));
    }

    fn anchored(plane: WindowPlane, e: Edges, before: (Rectangle<i32, Logical>, (f32, f32)), after: (Rectangle<i32, Logical>, (f32, f32))) {
        let centre = Vector3::new(0.1, -0.2, -0.5);
        let anchor = plane.point(centre, before.1, anchor_px(e, before.0));
        let moved = plane.centre_for(anchor, after.1, anchor_px(e, after.0));
        let again = plane.point(moved, after.1, anchor_px(e, after.0));
        assert!(close(again, anchor), "{again:?} vs {anchor:?}");
        // The anchor stays in the window's plane: the centre only moved along it.
        assert!((moved - centre).dot(plane.normal()).abs() < 1e-6);
    }

    #[test]
    fn the_opposite_edge_stays_put_on_a_reclined_window() {
        let rect = |x, y, w, h| Rectangle::new((x, y).into(), (w, h).into());
        // Right edge: the left edge is the anchor.
        anchored(reclined(), edges(false, true, false, false),
            (rect(0, 0, 800, 600), (800.0, 600.0)), (rect(0, 0, 1000, 600), (1000.0, 600.0)));
        // Left edge: the right edge is the anchor.
        anchored(reclined(), edges(true, false, false, false),
            (rect(0, 0, 800, 600), (800.0, 600.0)), (rect(0, 0, 640, 600), (640.0, 600.0)));
        // Top-left corner: the bottom-right corner is the anchor.
        anchored(reclined(), edges(true, false, true, false),
            (rect(0, 0, 800, 600), (800.0, 600.0)), (rect(0, 0, 900, 700), (900.0, 700.0)));
        // A CSD shadow: geometry inset 20 px in a larger buffer.
        anchored(reclined(), edges(true, false, true, false),
            (rect(20, 20, 800, 600), (840.0, 640.0)), (rect(20, 20, 1000, 750), (1040.0, 790.0)));
        anchored(facing(), edges(false, true, false, true),
            (rect(20, 20, 800, 600), (840.0, 640.0)), (rect(20, 20, 500, 400), (540.0, 440.0)));
    }

    #[test]
    fn a_right_grab_moves_the_centre_half_the_growth_along_the_window() {
        let plane = reclined();
        let centre = Vector3::new(0.0, 0.0, 0.0);
        let e = edges(false, true, false, false);
        let rect = |w| Rectangle::new((0, 0).into(), (w, 600).into());
        let anchor = plane.point(centre, (800.0, 600.0), anchor_px(e, rect(800)));
        let moved = plane.centre_for(anchor, (1000.0, 600.0), anchor_px(e, rect(1000)));
        let right = plane.rotation * Vector3::unit_x();
        assert!(close(moved - centre, right * 100.0 * UPP), "{:?}", moved - centre);
    }

    #[test]
    fn corner_cursors_name_the_corner() {
        assert_eq!(Edges::from_xdg(ResizeEdge::TopLeft).unwrap().cursor(), CursorIcon::NwResize);
        assert_eq!(Edges::from_xdg(ResizeEdge::BottomRight).unwrap().cursor(), CursorIcon::SeResize);
        assert_eq!(Edges::from_xdg(ResizeEdge::Left).unwrap().cursor(), CursorIcon::WResize);
        assert_eq!(Edges::from_xdg(ResizeEdge::Top).unwrap().cursor(), CursorIcon::NResize);
        assert!(Edges::from_xdg(ResizeEdge::None).is_none());
    }
}
