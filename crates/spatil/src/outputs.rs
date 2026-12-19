//! The outputs Spatil drives: one slot per monitor, with its place, camera, target and state.

use std::time::Duration;

use smithay::output::Output;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::utils::{Logical, Point, Rectangle, Transform};
use smithay::wayland::presentation::PresentationFeedbackCallback;
use smithay::wayland::session_lock::LockSurface;

use crate::backend::OutputTarget;
use crate::familiar::output_power::{OutputPower, PowerCause};
use crate::frame_stats::FrameStats;
use crate::output::OutputInfo;
use crate::renderer::{FrameDraw, LockView, RenderTarget};
use crate::renderer::pipeline::Camera;
use crate::state::SpatilState;

/// Scanout bookkeeping for one CRTC (unused nested).
#[derive(Debug, Default, Clone, Copy)]
pub struct Vblank {
    pub last: Option<Duration>,
    pub front: usize,
    pub first_flip_done: bool,
}

/// The output's part of a session lock.
#[derive(Default)]
pub struct LockSlot {
    pub surface: Option<LockSurface>,
    /// A lock frame has been on screen.
    pub presented: bool,
}

pub struct OutputSlot {
    pub output: Output,
    pub global: GlobalId,
    pub info: OutputInfo,
    pub position: Point<i32, Logical>,
    pub scale: f64,
    pub transform: Transform,
    /// The pixels it renders at.
    pub render_size: (u32, u32),
    pub camera: Camera,
    pub target: OutputTarget,
    pub depth: wgpu::TextureView,
    pub vblank: Vblank,
    pub frame_stats: FrameStats,
    pub presentation_in_flight: Vec<PresentationFeedbackCallback>,
    pub power: OutputPower,
    pub idle_dimmed: bool,
    pub lock: LockSlot,
    pub last_frame: FrameDraw,
}

impl OutputSlot {
    pub fn name(&self) -> &str {
        &self.info.name
    }

    /// Its rectangle in the global layout space.
    pub fn rect(&self) -> Rectangle<i32, Logical> {
        let w = (self.render_size.0 as f64 / self.scale).round() as i32;
        let h = (self.render_size.1 as f64 / self.scale).round() as i32;
        Rectangle::new(self.position, (w.max(1), h.max(1)).into())
    }

    /// A global point in this output's own coordinates.
    pub fn local(&self, point: Point<f64, Logical>) -> Point<f64, Logical> {
        point - self.position.to_f64()
    }

    pub fn size(&self) -> (f64, f64) {
        (self.render_size.0.max(1) as f64, self.render_size.1.max(1) as f64)
    }
}

/// The slot whose rectangle holds `point`.
pub fn index_at(rects: &[Rectangle<i32, Logical>], point: Point<f64, Logical>) -> Option<usize> {
    rects.iter().position(|r| {
        let (x, y) = (point.x, point.y);
        x >= r.loc.x as f64 && y >= r.loc.y as f64 && x < (r.loc.x + r.size.w) as f64 && y < (r.loc.y + r.size.h) as f64
    })
}

/// For each connector in order, the first CRTC it can use that no earlier connector took.
pub fn assign_crtcs<C: Copy + PartialEq>(possible: &[Vec<C>]) -> Vec<Option<C>> {
    let mut taken: Vec<C> = Vec::new();
    possible
        .iter()
        .map(|crtcs| {
            let crtc = crtcs.iter().copied().find(|c| !taken.contains(c));
            taken.extend(crtc);
            crtc
        })
        .collect()
}

/// `point` if an output holds it, else the nearest point of the nearest output.
pub fn clamp_to(rects: &[Rectangle<i32, Logical>], point: Point<f64, Logical>) -> Point<f64, Logical> {
    if index_at(rects, point).is_some() {
        return point;
    }
    rects
        .iter()
        .map(|r| {
            let x = point.x.clamp(r.loc.x as f64, (r.loc.x + r.size.w) as f64 - 1.0);
            let y = point.y.clamp(r.loc.y as f64, (r.loc.y + r.size.h) as f64 - 1.0);
            Point::<f64, Logical>::from((x, y))
        })
        .min_by(|a, b| {
            let da = (a.x - point.x).powi(2) + (a.y - point.y).powi(2);
            let db = (b.x - point.x).powi(2) + (b.y - point.y).powi(2);
            da.total_cmp(&db)
        })
        .unwrap_or(point)
}

/// The smallest rectangle holding every output.
pub fn union(rects: &[Rectangle<i32, Logical>]) -> Option<Rectangle<i32, Logical>> {
    let first = *rects.first()?;
    Some(rects[1..].iter().fold(first, |acc, r| acc.merge(*r)))
}

#[derive(Default)]
pub struct Outputs {
    slots: Vec<OutputSlot>,
}

impl Outputs {
    pub fn iter(&self) -> impl Iterator<Item = &OutputSlot> {
        self.slots.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut OutputSlot> {
        self.slots.iter_mut()
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// The output Familiar and the HUD live on.
    pub fn primary(&self) -> Option<&OutputSlot> {
        self.slots.first()
    }

    pub fn primary_mut(&mut self) -> Option<&mut OutputSlot> {
        self.slots.first_mut()
    }

    pub fn get(&self, index: usize) -> Option<&OutputSlot> {
        self.slots.get(index)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut OutputSlot> {
        self.slots.get_mut(index)
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.slots.iter().position(|s| s.name() == name)
    }

    /// The slot under a global point, else the primary's.
    pub fn index_at(&self, point: Point<f64, Logical>) -> Option<usize> {
        index_at(&self.rects(), point).or((!self.slots.is_empty()).then_some(0))
    }

    pub fn by_name(&self, name: &str) -> Option<&OutputSlot> {
        self.slots.iter().find(|s| s.name() == name)
    }

    pub fn by_name_mut(&mut self, name: &str) -> Option<&mut OutputSlot> {
        self.slots.iter_mut().find(|s| s.name() == name)
    }

    pub fn by_output(&self, output: &Output) -> Option<&OutputSlot> {
        self.slots.iter().find(|s| &s.output == output)
    }

    pub fn by_output_mut(&mut self, output: &Output) -> Option<&mut OutputSlot> {
        self.slots.iter_mut().find(|s| &s.output == output)
    }

    fn rects(&self) -> Vec<Rectangle<i32, Logical>> {
        self.slots.iter().map(OutputSlot::rect).collect()
    }

    /// The output under a global point, else the primary.
    pub fn at(&self, point: Point<f64, Logical>) -> Option<&OutputSlot> {
        index_at(&self.rects(), point).map(|i| &self.slots[i]).or_else(|| self.primary())
    }

    /// The smallest rectangle holding every output.
    pub fn bounds(&self) -> Rectangle<i32, Logical> {
        union(&self.rects()).unwrap_or_else(|| Rectangle::from_size((1, 1).into()))
    }

    /// The pointer kept on some output.
    pub fn clamp(&self, point: Point<f64, Logical>) -> Point<f64, Logical> {
        clamp_to(&self.rects(), point)
    }

    pub(crate) fn push(&mut self, slot: OutputSlot) {
        self.slots.push(slot);
    }
}

/// What a backend hands over to add an output.
pub struct NewOutput {
    pub info: OutputInfo,
    pub target: OutputTarget,
    pub render_size: (u32, u32),
    pub position: Point<i32, Logical>,
}

impl SpatilState {
    /// The one way an output joins: its `wl_output` global, depth buffer, camera and state.
    pub fn add_output(&mut self, new: NewOutput) -> String {
        let NewOutput { info, target, render_size, position } = new;
        let (output, global) = info.to_output(&self.display_handle, position);
        let (w, h) = (render_size.0.max(1), render_size.1.max(1));
        let depth = spatil_hud::render::gpu::create_depth_view(&self.wgpu_state.device, w, h);
        let mut camera = self.wgpu_state.eye;
        camera.set_aspect(w as f32 / h as f32);
        let mut frame_stats = FrameStats::new(self.frame_stats_log);
        frame_stats.set_refresh_hz((info.current.refresh as u32 + 500) / 1000);
        let name = info.name.clone();
        if self.outputs.is_empty() {
            self.wgpu_state.set_hud_size(w, h);
        }
        self.outputs.push(OutputSlot {
            output,
            global,
            info,
            position,
            scale: 1.0,
            transform: Transform::Normal,
            render_size: (w, h),
            camera,
            target,
            depth,
            vblank: Vblank::default(),
            frame_stats,
            presentation_in_flight: Vec::new(),
            power: OutputPower { on: true, cause: PowerCause::Start },
            idle_dimmed: false,
            lock: LockSlot::default(),
            last_frame: FrameDraw::default(),
        });
        name
    }

    /// Draws output `index`'s frame and keeps what it drew.
    pub fn render_output(&mut self, index: usize, view: &wgpu::TextureView) -> FrameDraw {
        let frame = self.draw_output(index, view);
        if let Some(slot) = self.outputs.get_mut(index) {
            slot.last_frame = frame;
        }
        frame
    }

    /// Draws output `index` into `view`: its camera, its lock surface, the HUD on the primary.
    pub fn draw_output(&mut self, index: usize, view: &wgpu::TextureView) -> FrameDraw {
        let locked = self.session_locked();
        let cursor_here = self.outputs.index_at(self.pointer_location) == Some(index);
        let Some(slot) = self.outputs.get(index) else { return FrameDraw::default() };
        let lock = locked.then(|| LockView { surface: slot.lock.surface.as_ref().map(|s| s.wl_surface().id()) });
        let target = RenderTarget {
            view,
            depth: &slot.depth,
            size: slot.render_size,
            origin: (slot.position.x as f32, slot.position.y as f32),
            camera: &slot.camera,
            hud: index == 0,
            cursor: cursor_here,
            off: !slot.power.on,
            lock: lock.as_ref(),
        };
        self.wgpu_state.render(&self.world, &target)
    }

    /// The output's render target changed size (a nested window resize, a mode change).
    pub fn resize_output(&mut self, name: &str, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        let primary = self.outputs.primary().is_some_and(|p| p.name() == name);
        let device = self.wgpu_state.device.clone();
        let Some(slot) = self.outputs.by_name_mut(name) else { return };
        slot.render_size = (width, height);
        slot.depth = spatil_hud::render::gpu::create_depth_view(&device, width, height);
        slot.camera.set_aspect(width as f32 / height as f32);
        if primary {
            self.wgpu_state.set_hud_size(width, height);
        }
    }

    /// Each output's camera for this frame, from the eye.
    pub(crate) fn derive_output_cameras(&mut self) {
        let eye = self.wgpu_state.eye;
        for slot in self.outputs.iter_mut() {
            let aspect = slot.render_size.0.max(1) as f32 / slot.render_size.1.max(1) as f32;
            slot.camera = eye;
            slot.camera.set_aspect(aspect);
        }
    }

    /// The camera that sees `point`: the one of the output under it.
    pub fn camera_at(&self, point: Point<f64, Logical>) -> Camera {
        self.outputs.at(point).map_or(self.wgpu_state.eye, |s| s.camera)
    }

    /// The primary output's size in its own pixels: the HUD's space.
    pub fn primary_size(&self) -> (f64, f64) {
        self.outputs.primary().map_or((1.0, 1.0), OutputSlot::size)
    }

    /// The primary output's `wl_output`.
    pub fn primary_output(&self) -> Option<Output> {
        self.outputs.primary().map(|s| s.output.clone())
    }
}

#[cfg(test)]
#[path = "tests/outputs.rs"]
mod tests;
