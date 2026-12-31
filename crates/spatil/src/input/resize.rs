//! Interactive resize on the window's own plane, anchored at the opposite edge.

use cgmath::{InnerSpace, Quaternion, Vector3};
use hecs::Entity;
use smithay::input::pointer::CursorIcon;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::{self, ResizeEdge};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Serial};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::{SurfaceCachedState, ToplevelSurface};

use crate::input::raycast::{self, Ray};
use crate::scene::animation::Tween;
use crate::scene::components::{Popup, Spring, Transform, Velocity, WaylandSurface};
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

/// The frame an app says its window has: without its shadow, say.
fn stated_geometry(surface: &WlSurface) -> Option<Rectangle<i32, Logical>> {
    with_states(surface, |states| states.cached_state.get::<SurfaceCachedState>().current().geometry).filter(|g| g.size.w > 0 && g.size.h > 0)
}

/// All a window covers: its own surface and what hangs from it, such as a title bar above it.
fn bounds(own: (u32, u32), parts: impl Iterator<Item = ((i32, i32), (u32, u32))>) -> Rectangle<i32, Logical> {
    let rect = |at: (i32, i32), size: (u32, u32)| Rectangle::new(at.into(), (size.0 as i32, size.1 as i32).into());
    parts.fold(rect((0, 0), own), |all, (at, size)| all.merge(rect(at, size)))
}

pub(crate) fn size_limits(surface: &WlSurface) -> ((i32, i32), (i32, i32)) {
    with_states(surface, |states| {
        let mut cached = states.cached_state.get::<SurfaceCachedState>();
        let current = cached.current();
        (
            (current.min_size.w, current.min_size.h),
            (current.max_size.w, current.max_size.h),
        )
    })
}

/// One size at a time for an app that is being resized: the next once it has answered the last.
#[derive(Debug, Default)]
pub(crate) struct Pace {
    size: Option<(i32, i32)>,
    unacked: Option<Serial>,
}

impl Pace {
    fn at(size: (i32, i32)) -> Self {
        Self { size: Some(size), unacked: None }
    }

    /// Whether to ask for `size` now. It is taken as asked for if so.
    pub(crate) fn ready(&mut self, size: (i32, i32)) -> bool {
        let ready = self.unacked.is_none() && self.size != Some(size);
        if ready {
            self.size = Some(size);
        }
        ready
    }

    pub(crate) fn sent(&mut self, serial: Option<Serial>) {
        self.unacked = serial.or(self.unacked);
    }

    pub(crate) fn acked(&mut self, serial: Serial) {
        if self.unacked.is_some_and(|pending| serial >= pending) {
            self.unacked = None;
        }
    }

    pub(crate) fn waits(&self) -> bool {
        self.unacked.is_some()
    }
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
    pace: Pace,
    pub released: bool,
}

impl Resize {
    pub(crate) fn units_per_px(&self) -> (f32, f32) {
        self.plane.units_per_px
    }
}

impl SpatilState {
    /// A window's frame, in pixels of its own surface.
    pub(crate) fn window_geometry(&self, surface: &WlSurface, size: (u32, u32)) -> Rectangle<i32, Logical> {
        stated_geometry(surface).unwrap_or_else(|| {
            let id = surface.id();
            let mut parts = self.world.query::<(&Popup, &WaylandSurface)>();
            let parts = parts.iter().filter(|(_, (popup, _))| popup.sub.as_ref().is_some_and(|sub| sub.level == 0 && sub.carrier == id));
            bounds(size, parts.map(|(_, (popup, part))| (popup.offset, part.size)).filter(|(_, size)| size.0 > 0 && size.1 > 0))
        })
    }

    pub fn begin_client_resize(
        &mut self,
        toplevel: &ToplevelSurface,
        entity: Entity,
        edges: Edges,
        cursor: Point<f64, Logical>,
    ) -> bool {
        if self.on_glass(entity) {
            return self.begin_client_line(entity, edges, cursor);
        }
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
        let geometry = self.window_geometry(toplevel.wl_surface(), buffer);
        let start_size = (geometry.size.w, geometry.size.h);
        let bufferf = (buffer.0 as f32, buffer.1 as f32);
        let anchor = plane.point(centre, bufferf, anchor_px(edges, geometry));

        self.world.remove_one::<Velocity>(entity).ok();
        self.world.remove_one::<Spring>(entity).ok();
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
            pace: Pace::at(start_size),
            released: false,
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
        let wanted = resize.wanted;
        if resize.released || !resize.pace.ready(wanted) {
            return;
        }
        resize.toplevel.with_pending_state(|state| {
            state.size = Some(wanted.into());
            state.states.set(xdg_toplevel::State::Resizing);
        });
        resize.pace.sent(Some(resize.toplevel.send_configure()));
    }

    pub fn resize_acked(&mut self, surface: &WlSurface, serial: Serial) {
        if let Some(resize) = &mut self.resize
            && resize.surface_id == surface.id()
        {
            resize.pace.acked(serial);
        }
    }

    pub fn end_resize(&mut self) {
        self.end_line();
        let Some(resize) = self.resize.as_mut().filter(|r| !r.released) else {
            return;
        };
        resize.released = true;
        let wanted = resize.wanted;
        resize.toplevel.with_pending_state(|state| {
            state.size = Some(wanted.into());
            state.states.unset(xdg_toplevel::State::Resizing);
        });
        resize.pace.sent(Some(resize.toplevel.send_configure()));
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
        let geometry = self.window_geometry(resize.toplevel.wl_surface(), buffer);
        let px = anchor_px(resize.edges, geometry);
        let centre = resize.plane.centre_for(resize.anchor, (buffer.0 as f32, buffer.1 as f32), px);
        if let Ok((transform, tween)) = self.world.query_one_mut::<(&mut Transform, Option<&mut Tween>)>(entity) {
            transform.translation = centre;
            if let Some(tween) = tween {
                tween.end.translation = centre;
            }
        }
        let done = resize.released && !resize.pace.waits();
        if done {
            self.resize = None;
            self.repin_dialog(entity);
            self.go_home(entity, self.config.animation.open_ms);
        }
    }

    pub fn drop_resize_of(&mut self, entity: Entity) {
        if self.resize.as_ref().is_some_and(|r| r.entity == entity) {
            self.resize = None;
        }
    }
}

#[cfg(test)]
#[path = "../tests/input/resize.rs"]
mod tests;
