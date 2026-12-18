//! The page's side: the canvas and the GPU, the landing's controls, and the console.

mod familiar;
mod screens;

use cgmath::Vector3;
use serde::Deserialize;
use spatil_config::SpatilConfig;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::console::{self, Reply};
use crate::render::Renderer;
use crate::scene::{PaneSpec, Pose, SITE_SCALE, Scene};
use spatil_hud::world::{arrange, focus, memory};

#[derive(Deserialize)]
struct Layout {
    pose: Pose,
    panes: Vec<PaneSpec>,
}

#[wasm_bindgen]
pub struct Spatil {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    view_format: wgpu::TextureFormat,
    renderer: Renderer,
    scene: Scene,
    last_ms: Option<f64>,
    dirty: bool,
    backend: String,
    adapter: String,
}

fn err(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

/// The page's clock, ms: the one pointer events are stamped with.
fn clock() -> f64 {
    web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now())
}

fn pose(a: &[f32]) -> Option<Pose> {
    let &[x, y, z, pitch, yaw, shift, fovy] = a else { return None };
    Some(Pose { eye: [x, y, z], pitch, yaw, shift, fovy })
}

struct Open {
    surface: wgpu::Surface<'static>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    size: (u32, u32),
}

/// A canvas's surface and its GPU; in WebGL each canvas has a GPU of its own.
async fn open_canvas(canvas: HtmlCanvasElement, backend: &str) -> Result<Open, JsValue> {
    let backends = match backend {
        "webgl" => wgpu::Backends::GL,
        "webgpu" => wgpu::Backends::BROWSER_WEBGPU,
        _ => wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL,
    };
    let instance = wgpu::util::new_instance_with_webgpu_detection(wgpu::InstanceDescriptor {
        backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    })
    .await;
    let size = (canvas.width().max(1), canvas.height().max(1));
    let surface = instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas)).map_err(err)?;
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })
        .await
        .map_err(err)?;
    let limits = match adapter.get_info().backend {
        wgpu::Backend::Gl => wgpu::Limits::downlevel_webgl2_defaults(),
        _ => wgpu::Limits::default(),
    }
    .using_resolution(adapter.limits());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor { label: None, required_limits: limits, ..Default::default() })
        .await
        .map_err(err)?;
    Ok(Open { surface, adapter, device, queue, size })
}

#[wasm_bindgen]
impl Spatil {
    /// `backend` is "webgpu", "webgl", or anything else for WebGPU where the browser has it.
    /// `layout` is the world as JSON: `{"pose": …, "panes": […]}`. The canvas is in device px,
    /// `css` the viewport in CSS px.
    pub async fn start(canvas: HtmlCanvasElement, backend: String, layout: String, css_w: f32, css_h: f32) -> Result<Spatil, JsValue> {
        console_error_panic_hook::set_once();
        let layout: Layout = serde_json::from_str(&layout).map_err(err)?;

        let Open { surface, adapter, device, queue, size: (width, height) } = open_canvas(canvas, &backend).await?;
        let info = adapter.get_info();

        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.first().copied().ok_or_else(|| err("the canvas offers no format"))?;
        // WebGPU canvases are never sRGB; a view of one in its sRGB twin is.
        let view_format = format.add_srgb_suffix();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: if view_format != format { vec![view_format] } else { vec![] },
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let mut scene = Scene::new(&SpatilConfig::default(), &layout.panes, layout.pose);
        scene.viewport = [css_w.max(1.0), css_h.max(1.0)];
        let renderer = Renderer::new(device, queue, view_format, (width, height), &scene);
        Ok(Spatil {
            surface,
            config,
            view_format,
            renderer,
            scene,
            last_ms: None,
            dirty: true,
            backend: format!("{:?}", info.backend),
            adapter: if info.name.is_empty() { info.driver } else { info.name },
        })
    }

    /// Advances to `now_ms` and draws the canvas; false once nothing moves and nothing changed.
    pub fn frame(&mut self, now_ms: f64) -> bool {
        let dt = self.last_ms.map_or(1000.0 / 60.0, |last| (now_ms - last) as f32);
        let now = js_sys::Date::new_0();
        self.scene.clock_hour = now.get_hours() as f32 + now.get_minutes() as f32 / 60.0;
        let replaying = self.scene.replay_step(now_ms);
        let moving = self.scene.tick(dt) || replaying;
        if !moving {
            self.scene.rested(now_ms);
        }
        self.last_ms = moving.then_some(now_ms);
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            _ => {
                self.surface.configure(&self.renderer.device, &self.config);
                return true;
            }
        };
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor { format: Some(self.view_format), ..Default::default() });
        self.renderer.render(&self.scene, &view);
        self.renderer.queue.present(texture);
        let changed = moving || self.dirty;
        self.dirty = false;
        changed
    }

    /// Every pane's CSS matrix, opacity, depth and visibility, `scene::STRIDE` floats each.
    pub fn panes(&self) -> Vec<f32> {
        self.scene.export()
    }

    pub fn resize(&mut self, width: u32, height: u32, css_w: f32, css_h: f32) {
        if width == 0 || height == 0 {
            return;
        }
        self.scene.viewport = [css_w.max(1.0), css_h.max(1.0)];
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.renderer.device, &self.config);
        self.renderer.resize(width, height);
        self.dirty = true;
    }

    /// `[x, y, z, pitch, yaw, shift, fovy]`: the camera travels there on the spring.
    pub fn camera_goal(&mut self, pose_: &[f32]) {
        self.scene.at(clock());
        if let Some(p) = pose(pose_) {
            self.scene.camera_goal(p);
            self.dirty = true;
        }
    }

    pub fn camera_cut(&mut self, pose_: &[f32]) {
        self.scene.at(clock());
        if let Some(p) = pose(pose_) {
            self.scene.camera_cut(p);
            self.dirty = true;
        }
    }

    pub fn camera(&self) -> Vec<f32> {
        let p = self.scene.pose();
        vec![p.eye[0], p.eye[1], p.eye[2], p.pitch, p.yaw, p.shift, p.fovy]
    }

    /// The chapter in view: the console numbers its windows, and speaks relative to `x, y, z`.
    pub fn set_origin(&mut self, chapter: u32, x: f32, y: f32, z: f32) {
        self.scene.group = chapter;
        self.scene.origin = Vector3::new(x, y, z);
    }

    /// Scales how high Aether lifts panes: 1 is the landing page's.
    pub fn set_aether_lift(&mut self, k: f32) {
        self.scene.aether_lift = k.max(0.0);
        self.dirty = true;
    }

    /// Stretches how far panes fade into the fog: 1 is the landing page's.
    pub fn set_fog_reach(&mut self, k: f32) {
        self.scene.fog_reach = k.max(0.1);
        self.dirty = true;
    }

    pub fn set_reveal(&mut self, goal: f32) {
        self.scene.set_reveal(goal);
        self.dirty = true;
    }

    pub fn reveal(&self) -> f32 {
        self.scene.reveal()
    }

    pub fn set_cut(&mut self, cut: bool) {
        self.scene.cut = cut;
        self.dirty = true;
    }

    pub fn place_on_screen(&mut self, i: usize, x: f32, y: f32, w: f32, h: f32, z: f32) {
        self.scene.place_on_screen(i, [x, y, w, h], z);
        self.dirty = true;
    }

    pub fn set_element_size(&mut self, i: usize, w: f32, h: f32) {
        self.scene.set_element_size(i, w, h);
        self.dirty = true;
    }

    pub fn set_hidden(&mut self, i: usize, hidden: bool) {
        if let Some(p) = self.scene.panes.get_mut(i) {
            p.hidden = hidden;
            self.dirty = true;
        }
    }

    /// Fades a pane away as the camera walks past it, or back as it returns.
    pub fn set_cleared(&mut self, i: usize, cleared: bool) {
        self.scene.set_cleared(i, cleared);
        self.dirty = true;
    }

    /// Sends a pane back where the page started it, on its spring or at once.
    pub fn send_home(&mut self, i: usize, at_once: bool) {
        self.scene.send_home(i, at_once);
        self.dirty = true;
    }

    /// Brings a pane to `x, y, z` in the chapter's coordinates; not a move undo takes back.
    pub fn stand(&mut self, i: usize, x: f32, y: f32, z: f32) {
        let to = self.scene.origin + Vector3::new(x, y, z);
        self.scene.pose_pane(i, to, 0.0);
        self.dirty = true;
    }

    pub fn grab(&mut self, i: usize, x: f32, y: f32, now_ms: f64) {
        self.scene.grab(i, x, y, now_ms);
        self.dirty = true;
    }

    pub fn drag(&mut self, x: f32, y: f32, now_ms: f64) {
        self.scene.drag(x, y, now_ms);
        self.dirty = true;
    }

    /// True if the release was a flick down, which minimized the pane.
    pub fn release(&mut self, now_ms: f64) -> bool {
        self.dirty = true;
        self.scene.release(now_ms)
    }

    pub fn minimized(&self, i: usize) -> bool {
        self.scene.panes.get(i).is_some_and(|p| p.minimized)
    }

    pub fn restore(&mut self, i: usize) {
        self.scene.at(clock());
        self.scene.restore(i);
        self.dirty = true;
    }

    pub fn present(&mut self, i: usize) {
        self.scene.at(clock());
        self.scene.present(i);
        self.dirty = true;
    }

    pub fn dismiss(&mut self) {
        self.scene.at(clock());
        self.scene.dismiss();
        self.dirty = true;
    }

    /// The presented pane, or -1.
    pub fn presented(&self) -> i32 {
        self.scene.presented().map_or(-1, |i| i as i32)
    }

    pub fn dim(&self) -> f32 {
        self.scene.dim()
    }

    pub fn tether(&mut self, child: usize, parent: usize) {
        self.scene.tether(child, parent);
        self.dirty = true;
    }

    pub fn untether(&mut self, i: usize) {
        self.scene.untether(i);
        self.dirty = true;
    }

    pub fn bend(&mut self, panes: &[u32], amount: f32) {
        let panes: Vec<usize> = panes.iter().map(|&i| i as usize).collect();
        self.scene.bend(&panes, amount);
        self.dirty = true;
    }

    pub fn tidy(&mut self, i: usize, back: bool) {
        self.scene.tidy(i, back);
        self.dirty = true;
    }

    pub fn frame_pane(&mut self, i: usize) {
        self.scene.at(clock());
        self.scene.frame(i);
        self.dirty = true;
    }

    pub fn unframe(&mut self) {
        self.scene.at(clock());
        self.scene.unframe();
        self.dirty = true;
    }

    /// Seats pane `i` at a place of the page's choosing: where, its yaw in degrees, its size in units.
    #[allow(clippy::too_many_arguments)]
    pub fn seat(&mut self, i: usize, x: f32, y: f32, z: f32, yaw: f32, w: f32, h: f32) {
        self.scene.seat(i, Vector3::new(x, y, z), yaw, [w, h]);
        self.dirty = true;
    }

    pub fn set_aether(&mut self, on: bool) {
        self.scene.set_aether(on);
        self.dirty = true;
    }

    pub fn is_aether(&self) -> bool {
        self.scene.is_aether()
    }

    pub fn aether(&self) -> f32 {
        self.scene.aether()
    }

    /// Turns one of the canvas's passes on or off: "shadows", "grid" or "particles".
    pub fn set_pass(&mut self, name: &str, on: bool) {
        match name {
            "shadows" => self.scene.shadows = on,
            "grid" => self.scene.grid = on,
            "particles" => self.scene.particles = on,
            _ => return,
        }
        self.dirty = true;
    }

    /// A `spatil.toml`, parsed by Spatil's own config types; empty if it applied, else the error.
    pub fn apply_config(&mut self, toml: &str) -> String {
        match spatil_config::parse(toml) {
            Ok(config) => {
                self.scene.apply_config(&config);
                self.dirty = true;
                String::new()
            }
            Err(e) => e,
        }
    }

    /// One console line; the reply as JSON: `{"ok":true}`, the event, or `{"error":"…"}`.
    pub fn console(&mut self, line: &str) -> String {
        self.scene.at(clock());
        self.dirty = true;
        match console::run(&mut self.scene, line) {
            Reply::Done => r#"{"ok":true}"#.to_string(),
            Reply::Event(json) => json,
            Reply::Error(message) => serde_json::json!({ "error": message }).to_string(),
        }
    }

    /// Fades Tidewater in behind the panes, or back out to the grid.
    pub fn set_tidewater(&mut self, on: bool) {
        self.scene.set_tidewater(on);
        self.dirty = true;
    }

    /// The sky's hour, 0..24; anything else follows the visitor's clock.
    pub fn set_hour(&mut self, hour: f32) {
        self.scene.hour = (0.0..=24.0).contains(&hour).then_some(hour);
        self.dirty = true;
    }

    pub fn set_calm(&mut self, calm: bool) {
        self.scene.calm = calm;
        self.dirty = true;
    }

    /// Where thrown panes may come to rest: the left, right and top edges, CSS px.
    pub fn set_reach(&mut self, left: f32, right: f32, top: f32) {
        self.scene.reach = Some([left, right, top]);
    }

    /// Brings the chapter's thrown panes back within reach; true if any moved.
    pub fn gather(&mut self) -> bool {
        self.scene.gather()
    }

    pub fn world_mix(&self) -> f32 {
        self.scene.world_mix()
    }

    /// Where a presented pane centres, as fractions of the viewport's width and height.
    pub fn set_present_at(&mut self, x: f32, y: f32) {
        self.scene.present_at = [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)];
        self.dirty = true;
    }

    /// Per pane in `panes`: its reflection's CSS matrix and 1 if it can be drawn, 17 floats each.
    pub fn mirrors(&self, panes: &[u32]) -> Vec<f32> {
        let panes: Vec<usize> = panes.iter().map(|&i| i as usize).collect();
        self.scene.mirrors(&panes)
    }

    /// Per pane in `panes`: its gain, pan and low-pass cutoff (Hz), heard from the camera.
    pub fn voices(&self, panes: &[u32]) -> Vec<f32> {
        panes
            .iter()
            .flat_map(|&i| self.scene.voice(i as usize).map_or([0.0, 0.0, 20_000.0], |v| [v.gain, v.pan, v.cutoff_hz]))
            .collect()
    }

    /// Puts the last moved pane back: the pane, or -1 if there was nothing to undo.
    pub fn undo(&mut self) -> i32 {
        self.dirty = true;
        self.scene.undo().map_or(-1, |i| i as i32)
    }

    /// The panes that stand somewhere other than where the page laid them out, as text.
    pub fn arrangement(&self) -> String {
        memory::encode(&self.scene.arrangement())
    }

    /// Sends the panes to the places `text` holds; false, and nothing moves, if it isn't one.
    pub fn apply_arrangement(&mut self, text: &str) -> bool {
        let Some(arrangement) = memory::decode(text) else { return false };
        if arrangement.iter().any(|(id, _)| *id as usize >= self.scene.panes.len()) {
            return false;
        }
        self.scene.apply(&arrangement);
        self.dirty = true;
        true
    }

    /// The timeline's first and last times, ms; empty before the world first rests.
    pub fn timeline_span(&self) -> Vec<f64> {
        self.scene.timeline_span().map_or(Vec::new(), |(a, b)| vec![a, b])
    }

    pub fn show_time(&mut self, t: f64) {
        self.scene.show_time(t);
        self.dirty = true;
    }

    pub fn end_show(&mut self) {
        self.scene.end_show();
        self.dirty = true;
    }

    /// Plays back the last 30 seconds; false if nothing happened in them.
    pub fn start_replay(&mut self) -> bool {
        self.dirty = true;
        self.scene.start_replay(clock())
    }

    pub fn stop_replay(&mut self) {
        self.scene.stop_replay();
        self.dirty = true;
    }

    pub fn replaying(&self) -> bool {
        self.scene.replaying()
    }

    pub fn replay_progress(&self) -> f32 {
        self.scene.replay_progress()
    }

    /// Pane `i` as the inspector shows it, JSON.
    pub fn inspect(&self, i: usize) -> String {
        self.scene.inspect(i).to_string()
    }

    /// A bug bundle's report, JSON, keyed as the compositor keys its own.
    pub fn bundle(&self) -> String {
        serde_json::json!({
            "scene": self.scene.bundle(),
            "build": { "version": env!("CARGO_PKG_VERSION") },
            "backend": self.backend,
            "adapter": self.adapter,
        })
        .to_string()
    }

    /// One step of the idle spring: `[value, velocity]` after `dt_ms` toward `goal`.
    pub fn ambient_step(&self, value: f32, velocity: f32, goal: f32, dt_ms: f32) -> Vec<f32> {
        let (k, c) = (self.scene.look.stiffness, self.scene.look.damping);
        let (v, vel) = spatil_hud::motion::spring_step(value, velocity, goal, k, c, dt_ms.clamp(0.0, 50.0) / 1000.0);
        vec![v, vel]
    }

    pub fn backend(&self) -> String {
        self.backend.clone()
    }

    pub fn adapter(&self) -> String {
        self.adapter.clone()
    }
}

/// Depth of field's blur, px, for a pane `gap` page units from the focus.
#[wasm_bindgen]
pub fn blur(gap: f32) -> f32 {
    focus::blur(gap / SITE_SCALE)
}

#[wasm_bindgen]
pub fn pull_focus(current: f32, target: f32, dt: f32) -> f32 {
    focus::pull_focus(current, target, dt)
}

/// Whether the X-ray peek clears a pane `distance` page units away, given the farthest in view.
#[wasm_bindgen]
pub fn see_through(distance: f32, farthest: f32) -> bool {
    focus::see_through(distance / SITE_SCALE, farthest / SITE_SCALE)
}

/// Whether screen point (`x`, `y`) is inside the lasso `outline`, given as x, y pairs.
#[wasm_bindgen]
pub fn in_lasso(outline: &[f32], x: f32, y: f32) -> bool {
    let outline: Vec<[f32; 2]> = outline.as_chunks::<2>().0.to_vec();
    arrange::in_lasso([x, y], &outline)
}

/// The JSON a console line sends: itself if it is JSON, else its `spatil msg` words parsed.
#[wasm_bindgen]
pub fn command_json(line: &str) -> String {
    match console::command(line) {
        Ok(cmd) => serde_json::to_string(&cmd).unwrap_or_default(),
        Err(message) => serde_json::json!({ "error": message }).to_string(),
    }
}

/// The idle cursor's flight onto the orb, as the compositor flies it: `[x, y, arrow alpha,
/// arrow angle, arrow shrink, hand, hide the real cursor]`.
#[wasm_bindgen]
pub fn idle_flight(ambient: f32, px: f32, py: f32, cx: f32, cy: f32, radius: f32, second_angle: f32) -> Vec<f32> {
    let f = spatil_hud::orb::flight_pose(ambient, (px, py), (cx, cy), radius, second_angle);
    vec![f.cursor_pos.0, f.cursor_pos.1, f.arrow_alpha, f.arrow_angle, f.arrow_shrink, f.hand, f.hide_real_cursor as u8 as f32]
}

/// Night light's linear-light multiplier for `kelvin`, as the compositor applies it.
#[wasm_bindgen]
pub fn night_light(kelvin: f32) -> Vec<f32> {
    spatil_hud::night_light::multiplier(kelvin).to_vec()
}
