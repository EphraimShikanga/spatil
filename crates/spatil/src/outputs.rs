//! The outputs Spatil drives: one slot per monitor, with its place, camera, target and state.

use std::time::Duration;

use std::collections::HashMap;

use cgmath::{EuclideanSpace, InnerSpace, Matrix4, Vector3, Vector4};

use smithay::output::Output;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::{GlobalId, ObjectId};
use smithay::utils::{Logical, Point, Rectangle, Transform};
use smithay::wayland::presentation::PresentationFeedbackCallback;
use smithay::wayland::session_lock::LockSurface;
use spatil_world::animation::Easing;
use spatil_world::body::{Body, Walk};
use spatil_world::camera::{Camera, lens_for};
use spatil_world::landing::Screen;

use crate::backend::OutputTarget;
use crate::shell::output_power::{OutputPower, PowerCause};
use crate::frame_stats::FrameStats;
use crate::output::OutputInfo;
use crate::renderer::{FrameDraw, LockView, RenderTarget};
use crate::renderer::magnifier::Glass;
use crate::renderer::rotate::{Rotated, turned};
use crate::redraw::{Next, Painting};
use spatil_config::OutputModel;
use crate::state::SpatilState;

/// Scanout bookkeeping for one CRTC (unused nested).
#[derive(Debug, Default, Clone, Copy)]
pub struct Vblank {
    /// When the last frame got there; None after a rest.
    pub last: Option<Duration>,
    /// The same, until the next frame has taken its step from it.
    pub landed: Option<Duration>,
    pub front: usize,
    pub first_flip_done: bool,
}

impl Vblank {
    pub fn landed_at(&mut self, now: Duration, stats: &mut FrameStats) {
        if let Some(last) = self.last.replace(now) {
            stats.record_interval(now.saturating_sub(last).as_secs_f32() * 1000.0);
        }
        self.landed = Some(now);
    }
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
    /// The scale a nested spec or the config asked for; applied from E6 on.
    pub requested_scale: f64,
    pub transform: Transform,
    /// The pixels it renders at, upright: the target's, turned by `transform`.
    pub render_size: (u32, u32),
    /// `[[output]] position`; None: right of the outputs that have one.
    pub wanted_position: Option<Point<i32, Logical>>,
    /// Its upright frame, when `transform` turns it onto the target.
    pub rotated: Option<Rotated>,
    /// Its picture is enlarged.
    pub(crate) lens: Option<crate::state::magnifier::Lens>,
    pub camera: Camera,
    /// Where you stand on it in `independent`, while the pointer is elsewhere.
    pub view: Body,
    pub target: OutputTarget,
    pub depth: wgpu::TextureView,
    pub vblank: Vblank,
    pub frame_stats: FrameStats,
    pub presentation_in_flight: Vec<PresentationFeedbackCallback>,
    pub power: OutputPower,
    pub idle_dimmed: bool,
    pub lock: LockSlot,
    pub last_frame: FrameDraw,
    pub painting: Painting,
    pub(crate) straight: crate::state::straight::Straight,
}

/// A frame on its way to a screen that doesn't show it as it is.
pub(crate) enum Upright {
    Turned(Rotated),
    Enlarged(Glass),
}

impl Upright {
    pub fn view(&self) -> &wgpu::TextureView {
        match self {
            Self::Turned(rotated) => &rotated.view,
            Self::Enlarged(glass) => &glass.view,
        }
    }
}

impl OutputSlot {
    pub fn name(&self) -> &str {
        &self.info.name
    }

    /// Its rectangle in the global layout space.
    pub fn rect(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.position, logical_size(self.render_size, self.scale).into())
    }

    /// Its pixels to one of the shell's units, where what Spatil draws is `size` times as large.
    pub fn shell_scale(&self, size: f32) -> f64 {
        self.requested_scale.max(0.1) * f64::from(size)
    }

    /// The target's pixels: `render_size` before the transform.
    pub fn target_size(&self) -> (u32, u32) {
        turned(self.render_size, self.transform)
    }

    /// A global point in this output's own coordinates.
    pub fn local(&self, point: Point<f64, Logical>) -> Point<f64, Logical> {
        point - self.position.to_f64()
    }

    /// As its camera sees through it now.
    pub fn screen(&self) -> Screen {
        let lens = self.camera.lens.unwrap_or_else(|| symmetric_lens(self.camera.fovy, self.camera.aspect));
        Screen::new(lens, self.size().1 as f32)
    }

    /// Its logical size: the layout's, the pointer's and the windows' units.
    pub fn size(&self) -> (f64, f64) {
        let r = self.rect().size;
        (r.w as f64, r.h as f64)
    }
}

/// `pixels` at `scale`, in logical units: what the layout, the pointer and windows use.
pub fn logical_size(pixels: (u32, u32), scale: f64) -> (i32, i32) {
    let side = |v: u32| ((v as f64 / scale.max(0.1)).round() as i32).max(1);
    (side(pixels.0), side(pixels.1))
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

/// The unit quad `model` places (x, y in -0.5..0.5), in clip space, clipped against the six
/// clip-space planes (wgpu depth, 0..w). A quad crossing the near plane keeps its part in front.
fn clip_quad(model: Matrix4<f32>, view_proj: Matrix4<f32>) -> Vec<Vector4<f32>> {
    let to_clip = view_proj * model;
    let mut poly: Vec<Vector4<f32>> = CORNERS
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
            break;
        }
    }
    poly
}

const CORNERS: [(f32, f32); 4] = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];

/// Whether all of the quad lands inside the view frustum.
pub fn quad_wholly_in_view(model: Matrix4<f32>, view_proj: Matrix4<f32>) -> bool {
    let to_clip = view_proj * model;
    CORNERS.iter().all(|&(x, y)| {
        let v = to_clip * Vector4::new(x, y, 0.0, 1.0);
        v.w > f32::EPSILON && v.x.abs() <= v.w && v.y.abs() <= v.w && v.z >= 0.0 && v.z <= v.w
    })
}

/// The first point on the way from `from` to `to` where the quad `model_at` places there is
/// wholly in view; `to` when none is.
pub fn pull_into_view(
    from: Vector3<f32>,
    to: Vector3<f32>,
    view_proj: Matrix4<f32>,
    model_at: impl Fn(Vector3<f32>) -> Matrix4<f32>,
) -> Vector3<f32> {
    const STEPS: u32 = 32;
    (0..=STEPS)
        .map(|i| from + (to - from) * (i as f32 / STEPS as f32))
        .find(|&p| quad_wholly_in_view(model_at(p), view_proj))
        .unwrap_or(to)
}

/// The point at the centre of the camera's view (its lens's centre, off-axis) as far ahead
/// as `point` is.
pub fn focus_at_depth(camera: &Camera, point: Vector3<f32>) -> Vector3<f32> {
    let eye = camera.eye.to_vec();
    let ahead = camera.forward();
    let (right, up) = camera.screen_axes();
    let (cx, cy) = camera.lens.map_or((0.0, 0.0), |[l, r, b, t]| ((l + r) / 2.0, (b + t) / 2.0));
    eye + (ahead + right * cx + up * cy) * (point - eye).dot(ahead)
}

/// The symmetric lens `fovy` and `aspect` give: what `lens: None` means.
pub fn symmetric_lens(fovy: f32, aspect: f32) -> [f32; 4] {
    let t = (fovy.to_radians() / 2.0).tan();
    [-t * aspect, t * aspect, -t, t]
}

/// The lens output `rect` gets under `model`, the primary at `primary`: none for the primary
/// and in mirror, else its slice of the primary's image plane.
pub fn model_lens(model: OutputModel, fovy: f32, primary: Rectangle<i32, Logical>, rect: Rectangle<i32, Logical>, is_primary: bool) -> Option<[f32; 4]> {
    let f = |r: Rectangle<i32, Logical>| [r.loc.x as f32, r.loc.y as f32, r.size.w as f32, r.size.h as f32];
    (!is_primary && model != OutputModel::Mirror).then(|| lens_for(fovy, f(primary), f(rect)))
}

/// Whether any of the quad lands inside the view frustum.
pub fn quad_in_view(model: Matrix4<f32>, view_proj: Matrix4<f32>) -> bool {
    !clip_quad(model, view_proj).is_empty()
}

/// The share of the screen the quad covers, 0..1.
pub fn quad_view_fraction(model: Matrix4<f32>, view_proj: Matrix4<f32>) -> f32 {
    let poly = clip_quad(model, view_proj);
    let ndc: Vec<(f32, f32)> = poly.iter().filter(|v| v.w > f32::EPSILON).map(|v| (v.x / v.w, v.y / v.w)).collect();
    if ndc.len() < 3 {
        return 0.0;
    }
    let twice: f32 = (0..ndc.len())
        .map(|i| {
            let (a, b) = (ndc[i], ndc[(i + 1) % ndc.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum();
    // NDC spans 2 x 2.
    (twice.abs() / 2.0 / 4.0).clamp(0.0, 1.0)
}

/// One nested output asked for: its window's size and the scale it will have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputSpec {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

/// `WxH` or `WxH@scale`.
pub fn parse_output_spec(entry: &str) -> Result<OutputSpec, String> {
    let entry = entry.trim();
    let (size, scale) = match entry.split_once('@') {
        Some((size, scale)) => (size, scale.trim().parse::<f64>().map_err(|_| format!("bad scale in \"{entry}\""))?),
        None => (entry, 1.0),
    };
    let (w, h) = size.trim().split_once(['x', 'X']).ok_or_else(|| format!("\"{entry}\" is not WIDTHxHEIGHT"))?;
    let width = w.trim().parse::<u32>().map_err(|_| format!("bad width in \"{entry}\""))?;
    let height = h.trim().parse::<u32>().map_err(|_| format!("bad height in \"{entry}\""))?;
    if width == 0 || height == 0 || !(0.25..=8.0).contains(&scale) {
        return Err(format!("\"{entry}\" is out of range"));
    }
    Ok(OutputSpec { width, height, scale })
}

/// A comma-separated list; bad entries come back as errors beside the good ones.
pub fn parse_output_specs(list: &str) -> (Vec<OutputSpec>, Vec<String>) {
    let mut specs = Vec::new();
    let mut errors = Vec::new();
    for entry in list.split(',').filter(|e| !e.trim().is_empty()) {
        match parse_output_spec(entry) {
            Ok(spec) => specs.push(spec),
            Err(err) => errors.push(err),
        }
    }
    (specs, errors)
}

/// Where the next output goes: right of every other, top-aligned.
pub fn next_position(rects: &[Rectangle<i32, Logical>]) -> Point<i32, Logical> {
    let x = rects.iter().map(|r| r.loc.x + r.size.w).max().unwrap_or(0);
    let y = rects.iter().map(|r| r.loc.y).min().unwrap_or(0);
    (x, y).into()
}

/// The nested output name for the `n`th window (1-based): `nested`, then `nested-2`…
pub fn nested_name(n: usize) -> String {
    if n <= 1 { "nested".into() } else { format!("nested-{n}") }
}

/// Whether a connector is the laptop's own panel.
pub fn is_panel(name: &str) -> bool {
    is_internal(name) || name == nested_name(1)
}

pub fn is_internal(connector: &str) -> bool {
    ["eDP", "LVDS", "DSI"].iter().any(|p| connector.starts_with(p))
}

/// The smallest rectangle holding every output.
pub fn union(rects: &[Rectangle<i32, Logical>]) -> Option<Rectangle<i32, Logical>> {
    let first = *rects.first()?;
    Some(rects[1..].iter().fold(first, |acc, r| acc.merge(*r)))
}

/// An output change only the backend can make (nested: opening or closing a window).
#[derive(Debug, Clone, PartialEq)]
pub enum OutputRequest {
    Add(OutputSpec),
    Remove(String),
    Resize(String, u32, u32),
}

pub struct LensEase {
    pub from: HashMap<String, [f32; 4]>,
    pub elapsed_ms: f32,
    pub duration_ms: f32,
}

/// The panel while the lid is closed and another screen is on: out of the layout, kept to
/// come back when the lid opens.
pub struct Parked {
    pub info: OutputInfo,
    pub target: OutputTarget,
    pub target_size: (u32, u32),
}

#[derive(Default)]
pub struct Outputs {
    slots: Vec<OutputSlot>,
    /// Waiting for the backend, which serves them after the loop's dispatch.
    pub requests: Vec<OutputRequest>,
    pub parked: Option<Parked>,
    /// Out of the layout by `[[output]] enabled = false`, kept dark to come back.
    pub disabled: Vec<Parked>,
    /// `docked()` when the outputs last settled: a change is a dock or an undock.
    pub was_docked: bool,
    /// `[outputs] model` changed: each output's lens when it did, eased away from.
    pub lens_ease: Option<LensEase>,
    /// Layer surfaces whose client named an output: closed when it goes.
    pub bound_layers: HashMap<ObjectId, String>,
    /// The output seen by the live body (`independent`: the one under the
    /// pointer; otherwise the primary).
    pub active: String,
    /// Leaving `independent`: the other outputs' views are still on their way to the primary's.
    pub views_settling: bool,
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

    /// The output the orb and the HUD live on.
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

    pub fn rects(&self) -> Vec<Rectangle<i32, Logical>> {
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

    /// Slot order by `primary_rank`, keeping the order within a rank.
    pub(crate) fn sort_by_rank(&mut self, configured: &str) {
        self.slots.sort_by_key(|s| primary_rank(s.name(), configured));
    }

    pub(crate) fn insert(&mut self, index: usize, slot: OutputSlot) {
        self.slots.insert(index.min(self.slots.len()), slot);
    }

    /// Some enabled output is not the panel.
    pub fn docked(&self) -> bool {
        self.slots.iter().any(|s| !is_panel(s.name()))
    }

    /// Whether `name` is in the layout or parked.
    pub fn known(&self, name: &str) -> bool {
        self.by_name(name).is_some()
            || self.parked.as_ref().is_some_and(|p| p.info.name == name)
            || self.disabled.iter().any(|p| p.info.name == name)
    }

    pub(crate) fn remove(&mut self, index: usize) -> OutputSlot {
        self.slots.remove(index)
    }

    /// Outputs with a wanted position go there; the rest line up to their right, top-aligned,
    /// in slot order.
    pub(crate) fn relayout(&mut self) {
        let placed: Vec<Placing> =
            self.slots.iter().map(|s| (s.wanted_position, (s.rect().size.w, s.rect().size.h))).collect();
        for (slot, at) in self.slots.iter_mut().zip(layout(&placed)) {
            if slot.position != at {
                slot.position = at;
                slot.output.change_current_state(None, None, None, Some(at));
            }
        }
    }
}

/// How long a removed output's global stays, disabled, before it is destroyed.
const GLOBAL_LINGER: Duration = Duration::from_secs(10);

/// Moves the layer surfaces that named no output (`bound` lists those that did).
fn move_layers(from: &Output, to: &Output, bound: &HashMap<ObjectId, String>) {
    let layers: Vec<_> = smithay::desktop::layer_map_for_output(from)
        .layers()
        .filter(|l| !bound.contains_key(&l.wl_surface().id()))
        .cloned()
        .collect();
    for layer in layers {
        smithay::desktop::layer_map_for_output(from).unmap_layer(&layer);
        if let Err(err) = smithay::desktop::layer_map_for_output(to).map_layer(&layer) {
            tracing::warn!("cannot move a layer surface to {}: {err}", to.name());
        }
    }
}

/// An output's wanted place, if any, and its size.
pub type Placing = (Option<Point<i32, Logical>>, (i32, i32));

/// Each output's place: its wanted one, else right of every output that has one, top-aligned.
pub fn layout(outputs: &[Placing]) -> Vec<Point<i32, Logical>> {
    let wanted: Vec<(Point<i32, Logical>, i32)> = outputs.iter().filter_map(|(at, (w, _))| at.map(|at| (at, *w))).collect();
    let mut x = wanted.iter().map(|(at, w)| at.x + w).max().unwrap_or(0);
    let y = wanted.iter().map(|(at, _)| at.y).min().unwrap_or(0);
    outputs
        .iter()
        .map(|(at, (w, _))| {
            at.unwrap_or_else(|| {
                let here = (x, y).into();
                x += w;
                here
            })
        })
        .collect()
}

/// What a backend hands over to add an output.
pub struct NewOutput {
    pub info: OutputInfo,
    pub target: OutputTarget,
    /// The target's pixels, before any `[[output]] transform`.
    pub target_size: (u32, u32),
}

/// Where an output goes in slot order: `[outputs] primary`, then the panel, then the rest.
pub fn primary_rank(name: &str, configured: &str) -> u8 {
    if !configured.is_empty() && name.eq_ignore_ascii_case(configured) {
        0
    } else if is_panel(name) {
        1
    } else {
        2
    }
}

impl SpatilState {
    /// The one way an output joins: its `wl_output` global, depth buffer, camera and state.
    /// It goes in after every output that ranks before it; at slot 0 it becomes the primary.
    pub fn add_output(&mut self, new: NewOutput) -> String {
        let NewOutput { info, target, target_size } = new;
        let configured = self.config.primary_connector().unwrap_or_default().to_string();
        let rank = primary_rank(&info.name, &configured);
        let index = self.outputs.iter().position(|s| primary_rank(s.name(), &configured) > rank).unwrap_or(self.outputs.len());
        let position = next_position(&self.outputs.rects()[..index]);
        let entry = crate::output_config::Applied::of(self.output_entry(&info));
        let (output, global) = info.to_output(&self.display_handle, position);
        output.change_current_state(None, Some(entry.transform), Some(crate::output_config::output_scale(entry.scale)), None);
        let (w, h) = turned((target_size.0.max(1), target_size.1.max(1)), entry.transform);
        let rotated = self.rotated_target((w, h), entry.transform);
        let depth = spatil_hud::render::gpu::create_depth_view(&self.wgpu_state.device, w, h);
        let mut camera = self.wgpu_state.eye;
        camera.set_aspect(w as f32 / h as f32);
        let mut frame_stats = FrameStats::new(self.frame_stats_log);
        frame_stats.set_refresh_hz((info.current.refresh as u32 + 500) / 1000);
        let name = info.name.clone();
        // Screen off is every output: one that joins while it is off joins off.
        let power = match self.outputs.primary() {
            Some(primary) if self.screen_off() => primary.power,
            _ => OutputPower { on: true, cause: PowerCause::Start },
        };
        tracing::info!(
            "output {name}: {}x{} at {},{} ({} {})",
            w, h, position.x, position.y, info.make, info.model
        );
        let old_primary = self.primary_output();
        // Its own view starts as its continuous slice: the primary's.
        let view = match self.outputs.primary().map(|p| p.name().to_string()) {
            Some(primary) => self.body_of(&primary),
            None => self.wgpu_state.body,
        };
        self.outputs.insert(index, OutputSlot {
            output: output.clone(),
            global,
            info,
            position,
            scale: entry.scale,
            requested_scale: entry.scale,
            transform: entry.transform,
            render_size: (w, h),
            wanted_position: entry.position,
            rotated,
            lens: None,
            camera,
            view,
            target,
            depth,
            vblank: Vblank::default(),
            frame_stats,
            presentation_in_flight: Vec::new(),
            power,
            idle_dimmed: false,
            lock: LockSlot::default(),
            last_frame: FrameDraw::default(),
            painting: Painting::default(),
            straight: Default::default(),
        });
        if index == 0
            && let Some(old) = old_primary
        {
            tracing::info!("output {name} is now the primary");
            move_layers(&old, &output, &self.outputs.bound_layers);
            self.rearrange_layers();
        }
        self.outputs.relayout();
        self.sync_hud();
        self.repose_raised();
        self.sync_output_heads();
        self.sync_ddc();
        self.wake("a screen");
        name
    }

    /// The one way an output leaves: its global goes (after clients have had time to see it
    /// disabled), what only it showed comes back into view, its layer surfaces close or move to
    /// the new primary, the pointer stays on screen. Refused for the last output.
    pub fn remove_output(&mut self, name: &str) -> Result<(), String> {
        self.detach_output(name).map(drop)
    }

    /// `remove_output`, handing back the slot: its target is the backend's to keep or drop.
    pub fn detach_output(&mut self, name: &str) -> Result<OutputSlot, String> {
        let index = self.outputs.index_of(name).ok_or_else(|| format!("no output called {name}"))?;
        self.detach_output_at(index)
    }

    /// `detach_output` by slot: a monitor re-plugged has, for a moment, two slots of its name.
    pub fn detach_output_at(&mut self, index: usize) -> Result<OutputSlot, String> {
        // The last screen on goes while the lid is closed: the panel comes back to take over.
        let index = match (self.outputs.len(), self.outputs.parked.is_some(), self.outputs.get(index)) {
            (1, true, Some(leaving)) => {
                let leaving = leaving.output.clone();
                tracing::info!("the last screen but the parked panel is leaving: the panel comes back");
                self.unpark_panel();
                self.outputs.iter().position(|s| s.output == leaving).unwrap_or(index)
            }
            _ => index,
        };
        let (name, output, seen_by) = self
            .outputs
            .get(index)
            .map(|s| (s.name().to_string(), s.output.clone(), s.camera.build_view_projection_matrix()))
            .ok_or_else(|| format!("no output {index}"))?;
        if self.outputs.len() == 1 {
            return Err(format!("{name} is the only output"));
        }
        self.cancel_drag();
        let was_primary = index == 0;
        let returned = self.return_presented_from(&output);
        self.forget_output(&output);
        let slot = self.outputs.remove(index);
        self.let_go_of_buffers();
        self.display_handle.disable_global::<SpatilState>(slot.global.clone());
        let global = slot.global.clone();
        let removed = self.loop_handle.insert_source(
            smithay::reexports::calloop::timer::Timer::from_duration(GLOBAL_LINGER),
            move |_, _, state: &mut SpatilState| {
                state.display_handle.remove_global::<SpatilState>(global.clone());
                smithay::reexports::calloop::timer::TimeoutAction::Drop
            },
        );
        if let Err(err) = removed {
            tracing::warn!("cannot schedule the removal of {name}'s global: {err}");
        }
        self.close_bound_layers(&name);
        if let Some(primary) = self.outputs.primary() {
            let new = primary.output.clone();
            move_layers(&slot.output, &new, &HashMap::new());
            if was_primary {
                tracing::info!("output {} is now the primary", new.name());
            }
        }
        self.outputs.relayout();
        self.sync_hud();
        self.pointer_location = self.outputs.clamp(self.pointer_location);
        self.rearrange_layers();
        self.rescue_stranded(seen_by, &returned);
        if self.outputs.active == name
            && let Some(primary) = self.outputs.primary()
        {
            if self.independent() {
                self.wgpu_state.body = primary.view;
            }
            self.outputs.active = primary.name().to_string();
        }
        self.repose_raised();
        self.wake("a screen");
        tracing::info!("output {name} removed");
        Ok(slot)
    }

    /// IPC: opens one more nested window as an output. Nested only.
    pub fn debug_output_add(&mut self, spec: &str) {
        if self.backend.native() {
            return tracing::warn!("debug_output_add is nested only");
        }
        match parse_output_spec(spec) {
            Ok(spec) => self.outputs.requests.push(OutputRequest::Add(spec)),
            Err(err) => tracing::warn!("debug_output_add: {err}"),
        }
    }

    /// IPC: closes a nested output's window. Nested only; never the last one.
    pub fn debug_output_remove(&mut self, name: &str) {
        if self.backend.native() {
            return tracing::warn!("debug_output_remove is nested only");
        }
        self.outputs.requests.push(OutputRequest::Remove(name.to_string()));
    }

    /// IPC: another size for a nested output. Nested only.
    pub fn debug_output_resize(&mut self, what: &str) {
        if self.backend.native() {
            return tracing::warn!("debug_output_resize is nested only");
        }
        let parsed = what.trim().split_once(' ').ok_or_else(|| "needs a name and WIDTHxHEIGHT".to_string());
        match parsed.and_then(|(name, size)| Ok((name, parse_output_spec(size)?))) {
            Ok((name, spec)) => self.outputs.requests.push(OutputRequest::Resize(name.to_string(), spec.width, spec.height)),
            Err(err) => tracing::warn!("debug_output_resize: {err}"),
        }
    }

    /// After the backend served the requests: what the outputs are now.
    pub fn broadcast_outputs(&mut self) {
        self.sync_output_heads();
        self.sync_ddc();
        let event = spatil_ipc::SpatilEvent::with_data("outputs", self.outputs_report());
        self.broadcast_event(&event);
    }

    /// Draws output `index`'s frame and keeps what it drew; a turned output draws upright, then
    /// turns onto `view`.
    pub fn render_output(&mut self, index: usize, view: &wgpu::TextureView) -> FrameDraw {
        let frame = self.draw_shared(index, view).unwrap_or_else(|| self.draw_turned(index, view));
        if let Some(slot) = self.outputs.get_mut(index) {
            slot.last_frame = frame;
        }
        self.serve_pictures();
        frame
    }

    /// For the monitor itself: this is the only way to what nobody else may see.
    fn draw_for_you(&mut self, index: usize, view: &wgpu::TextureView) -> FrameDraw {
        self.with_target(index, view, true, |gpu, world, target| gpu.render_for_you(world, target)).unwrap_or_default()
    }

    pub(crate) fn draw_turned(&mut self, index: usize, view: &wgpu::TextureView) -> FrameDraw {
        let Some(upright) = self.take_upright(index) else { return self.draw_for_you(index, view) };
        let frame = self.draw_for_you(index, upright.view());
        self.show_upright(index, upright, view);
        frame
    }

    /// What output `index` is drawn into first; None: straight onto its screen.
    pub(crate) fn take_upright(&mut self, index: usize) -> Option<Upright> {
        if let Some(glass) = self.take_glass(index) {
            return Some(Upright::Enlarged(glass));
        }
        self.outputs.get_mut(index).and_then(|slot| slot.rotated.take()).map(Upright::Turned)
    }

    /// Puts it on the screen, and keeps it for the next frame.
    pub(crate) fn show_upright(&mut self, index: usize, upright: Upright, view: &wgpu::TextureView) {
        match upright {
            Upright::Turned(rotated) => {
                let gpu = &self.wgpu_state;
                gpu.rotate_pipeline.draw(&gpu.device, &gpu.queue, &rotated, view);
                if let Some(slot) = self.outputs.get_mut(index) {
                    slot.rotated = Some(rotated);
                }
            }
            Upright::Enlarged(glass) => self.show_enlarged(index, glass, view),
        }
    }

    /// Draws output `index` into `view`: its camera, its lock surface, the HUD on the primary.
    pub fn draw_output(&mut self, index: usize, view: &wgpu::TextureView) -> FrameDraw {
        self.with_target(index, view, true, |gpu, world, target| gpu.render(world, target)).unwrap_or_default()
    }

    /// `draw` gets output `index` as a target on `view`; `finished`: with its cursor and night
    /// light.
    pub(crate) fn with_target<T>(
        &mut self,
        index: usize,
        view: &wgpu::TextureView,
        finished: bool,
        draw: impl FnOnce(&mut crate::renderer::WgpuState, &hecs::World, &RenderTarget) -> T,
    ) -> Option<T> {
        let locked = self.session_locked();
        let cursor_here = self.outputs.index_at(self.pointer_location) == Some(index);
        let slot = self.outputs.get(index)?;
        let lock = locked.then(|| LockView { surface: slot.lock.surface.as_ref().map(|s| s.wl_surface().id()) });
        let target = RenderTarget {
            name: slot.name(),
            view,
            depth: &slot.depth,
            size: slot.render_size,
            scale: slot.scale,
            origin: (slot.position.x as f32, slot.position.y as f32),
            camera: &slot.camera,
            screen: slot.screen(),
            own_view: self.independent(),
            veil: self.body_of(slot.name()).veil(),
            hud: self.hud_slot().is_some_and(|h| h.name() == slot.name()),
            cursor: cursor_here,
            finished,
            world_only: false,
            off: !slot.power.on,
            lock: lock.as_ref(),
        };
        Some(draw(&mut self.wgpu_state, &self.world, &target))
    }

    /// The output's render target changed size (a nested window resize, a mode change) or
    /// its transform changed: `width` × `height` is the target's, before the transform.
    pub fn resize_output(&mut self, name: &str, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        let device = self.wgpu_state.device.clone();
        let Some(transform) = self.outputs.by_name(name).map(|s| s.transform) else { return };
        let (width, height) = turned((width, height), transform);
        let rotated = self.rotated_target((width, height), transform);
        let Some(slot) = self.outputs.by_name_mut(name) else { return };
        slot.render_size = (width, height);
        slot.rotated = rotated;
        slot.depth = spatil_hud::render::gpu::create_depth_view(&device, width, height);
        slot.camera.set_aspect(width as f32 / height as f32);
        self.sync_hud();
        self.repose_raised();
    }

    /// The upright frame a turned output draws into first; None for an upright one.
    pub(crate) fn rotated_target(&self, size: (u32, u32), transform: Transform) -> Option<Rotated> {
        let gpu = &self.wgpu_state;
        (transform != Transform::Normal).then(|| gpu.rotate_pipeline.target(&gpu.device, gpu.format, size, transform))
    }

    /// Each output's camera for this frame: the eye, through its own lens.
    pub(crate) fn derive_output_cameras(&mut self) {
        self.sync_active_view();
        let eye = self.wgpu_state.eye;
        let own_views = self.independent() || self.outputs.views_settling;
        let model = self.config.outputs.model_mode().0;
        let Some(primary) = self.outputs.primary().map(|p| p.rect()) else { return };
        let ease = self.outputs.lens_ease.as_ref().map(|e| {
            let t = Easing::EaseInOutCubic.apply(e.elapsed_ms / e.duration_ms.max(1.0));
            (&e.from, t)
        });
        for (i, slot) in self.outputs.slots.iter_mut().enumerate() {
            let aspect = slot.render_size.0.max(1) as f32 / slot.render_size.1.max(1) as f32;
            slot.camera = if own_views && slot.info.name != self.outputs.active { self.wgpu_state.eye_of(&slot.view) } else { eye };
            slot.camera.set_aspect(aspect);
            let lens = model_lens(model, eye.fovy, primary, slot.rect(), i == 0);
            slot.camera.lens = match ease.and_then(|(from, t)| from.get(slot.info.name.as_str()).map(|f| (*f, t))) {
                Some((from, t)) => {
                    let to = lens.unwrap_or_else(|| symmetric_lens(eye.fovy, aspect));
                    Some(std::array::from_fn(|k| from[k] + (to[k] - from[k]) * t))
                }
                None => lens,
            };
        }
        let union = self.outputs.bounds();
        self.wgpu_state.set_world_extent(
            (union.size.w.max(1) as u32, union.size.h.max(1) as u32),
            (primary.size.w.max(1) as u32, primary.size.h.max(1) as u32),
        );
    }

    /// `[outputs] primary` changed: the slots re-rank, and a new primary takes the HUD and the
    /// layers.
    pub fn reorder_outputs(&mut self) {
        let configured = self.config.primary_connector().unwrap_or_default().to_string();
        let old = self.primary_output();
        self.outputs.sort_by_rank(&configured);
        if let (Some(old), Some(primary)) = (old, self.outputs.primary()) {
            if primary.output != old {
                let new = primary.output.clone();
                move_layers(&old, &new, &self.outputs.bound_layers);
                tracing::info!("output {} is now the primary", new.name());
            }
        }
        self.outputs.relayout();
        self.sync_hud();
        self.pointer_location = self.outputs.clamp(self.pointer_location);
        self.rearrange_layers();
        self.broadcast_outputs();
        self.repose_raised();
    }

    pub(crate) fn independent(&self) -> bool {
        self.config.outputs.model_mode().0 == OutputModel::Independent
    }

    /// The body output `name` is seen by now.
    pub(crate) fn body_of(&self, name: &str) -> Body {
        let own = self.outputs.active != name && (self.independent() || self.outputs.views_settling);
        match self.outputs.by_name(name) {
            Some(slot) if own => slot.view,
            _ => self.wgpu_state.body,
        }
    }

    /// The live body belongs to the output under the pointer in `independent`, else to the
    /// primary.
    pub(crate) fn sync_active_view(&mut self) {
        let Some(primary) = self.outputs.primary().map(|p| p.name().to_string()) else { return };
        if !self.independent() {
            if !self.outputs.views_settling {
                self.outputs.active = primary;
            }
            return;
        }
        let want = self.outputs.at(self.pointer_location).map_or(primary, |s| s.name().to_string());
        if want == self.outputs.active {
            return;
        }
        let live = self.wgpu_state.body;
        let old = std::mem::replace(&mut self.outputs.active, want.clone());
        if let Some(slot) = self.outputs.by_name_mut(&old) {
            slot.view = live;
        }
        if let Some(slot) = self.outputs.by_name(&want) {
            self.wgpu_state.body = slot.view;
        }
    }

    /// The other outputs' own bodies finish their trips; leaving `independent`, they travel to
    /// the primary's and then give way to it.
    pub(crate) fn tick_output_views(&mut self, dt_ms: f32) -> Next {
        let independent = self.independent();
        if !independent && !self.outputs.views_settling {
            return Next::Rest;
        }
        let mut moves = false;
        let (live, family) = (self.wgpu_state.body, self.wgpu_state.family());
        let travel = self.travel();
        let active = self.outputs.active.clone();
        let mut settled = true;
        for slot in self.outputs.slots.iter_mut().filter(|s| s.info.name != active) {
            if !independent {
                slot.view.go(live.place(), travel);
            }
            slot.view.tick(dt_ms / 1000.0, Walk::default(), family);
            moves |= slot.view.moving();
            settled &= !slot.view.moving() && slot.view.pose().close_to(live.pose());
        }
        if !independent && settled {
            self.outputs.views_settling = false;
            moves = true;
        }
        Next::moving(moves || self.outputs.views_settling)
    }

    /// Level, straight ahead, at eye height; another output in `independent` goes back to its
    /// continuous slice, where you stand on the primary.
    pub fn reset_view(&mut self) {
        let primary = self.outputs.primary().map(|p| p.name().to_string()).unwrap_or_default();
        if self.independent() && self.outputs.active != primary {
            let home = self.body_of(&primary).place();
            self.go_to_place(home);
        } else {
            let (family, travel) = (self.wgpu_state.family(), self.travel());
            self.wgpu_state.body.reset(family, travel);
        }
    }

    /// `[outputs] model` changed: every output eases from the lens it has now.
    pub fn output_model_changed(&mut self, old: OutputModel) {
        let new = self.config.outputs.model_mode().0;
        let live = self.wgpu_state.body;
        if new == OutputModel::Independent && old != OutputModel::Independent {
            for slot in self.outputs.slots.iter_mut() {
                slot.view = live;
            }
            self.outputs.views_settling = false;
        } else if old == OutputModel::Independent && new != OutputModel::Independent {
            // The live body goes back to the primary; the others travel to it.
            let primary = self.outputs.primary().map(|p| p.name().to_string()).unwrap_or_default();
            if self.outputs.active != primary {
                let active = std::mem::replace(&mut self.outputs.active, primary.clone());
                if let Some(slot) = self.outputs.by_name_mut(&active) {
                    slot.view = live;
                }
                if let Some(slot) = self.outputs.by_name(&primary) {
                    self.wgpu_state.body = slot.view;
                }
            }
            self.outputs.views_settling = true;
        }
        let from = self
            .outputs
            .iter()
            .map(|s| (s.info.name.clone(), s.camera.lens.unwrap_or_else(|| symmetric_lens(s.camera.fovy, s.camera.aspect))))
            .collect();
        let duration_ms = if self.config.animation.enabled { self.config.animation.switch_ms } else { 0.0 };
        self.outputs.lens_ease = Some(LensEase { from, elapsed_ms: 0.0, duration_ms });
        self.repose_raised();
    }

    pub(crate) fn tick_lens_ease(&mut self, dt_ms: f32) -> Next {
        if let Some(ease) = self.outputs.lens_ease.as_mut() {
            ease.elapsed_ms += dt_ms;
            if ease.elapsed_ms >= ease.duration_ms {
                self.outputs.lens_ease = None;
            }
        }
        Next::moving(self.outputs.lens_ease.is_some())
    }

    /// The camera that sees `point`: the one of the output under it.
    pub fn camera_at(&self, point: Point<f64, Logical>) -> Camera {
        self.outputs.at(point).map_or(self.wgpu_state.eye, |s| s.camera)
    }

    /// The primary output's size in its own pixels: the HUD's space.
    pub fn primary_size(&self) -> (f64, f64) {
        self.outputs.primary().map_or((1.0, 1.0), OutputSlot::size)
    }

    /// The output the orb and its HUD are on: the one it was left on, else the
    /// primary.
    pub fn hud_slot(&self) -> Option<&OutputSlot> {
        self.choosing_slot().or(self.password_slot()).or(self.drawer_slot()).or(self.orb_slot())
    }

    /// The output the orb lives on, wherever the drawer has taken it.
    pub fn orb_slot(&self) -> Option<&OutputSlot> {
        self.hud_output.as_deref().and_then(|n| self.outputs.by_name(n)).or(self.outputs.primary())
    }

    /// A global point in the HUD's coordinates; far off when it is on another output.
    pub fn hud_point(&self, point: Point<f64, Logical>) -> spatil_shell::geom::Point {
        let Some(hud) = self.hud_slot() else { return spatil_shell::geom::Point { x: point.x, y: point.y } };
        if self.outputs.at(point).is_some_and(|s| s.name() != hud.name()) {
            return spatil_shell::geom::Point { x: -1.0e6, y: -1.0e6 };
        }
        let local = point - hud.position.to_f64();
        let k = self.shell_divisor();
        spatil_shell::geom::Point { x: local.x / k, y: local.y / k }
    }

    /// Sizes the HUD to its output, at that output's scale, and the eye to the primary's aspect,
    /// when any of them changed.
    pub fn sync_hud(&mut self) {
        if let Some(primary) = self.outputs.primary() {
            let (w, h) = primary.render_size;
            self.wgpu_state.eye.set_aspect(w.max(1) as f32 / h.max(1) as f32);
        }
        let Some((hud, scale)) = self.hud_slot().map(|s| ((s.name().to_string(), s.render_size), s.shell_scale(self.config.seeing.size) as f32)) else {
            return;
        };
        let rescaled = (self.wgpu_state.hud.scale - scale).abs() > 1e-4;
        if rescaled {
            self.wgpu_state.hud.scale = scale;
        }
        if hud != self.hud_host || rescaled {
            let moved = hud.0 != self.hud_host.0;
            self.wgpu_state.set_hud_size(hud.1.0, hud.1.1);
            self.hud_host = hud;
            if moved {
                tracing::info!("the orb is on {}", self.hud_host.0);
            }
            if moved || rescaled {
                self.shell_facts();
            }
        }
    }

    /// Logical units per HUD unit on the orb's output: 1 whenever the shell is drawn at its
    /// screen's scale.
    pub(crate) fn shell_divisor(&self) -> f64 {
        let k = self.wgpu_state.hud.scale.max(0.1) as f64;
        self.hud_slot().map_or(k, |slot| k / slot.scale)
    }

    /// The `wl_output` the pointer is on, else the primary's: where a new window opens.
    pub fn output_under_pointer(&self) -> Option<Output> {
        self.outputs.at(self.pointer_location).or(self.outputs.primary()).map(|s| s.output.clone())
    }

    /// The primary output's `wl_output`.
    pub fn primary_output(&self) -> Option<Output> {
        self.outputs.primary().map(|s| s.output.clone())
    }
}

#[cfg(test)]
#[path = "tests/outputs.rs"]
mod tests;
