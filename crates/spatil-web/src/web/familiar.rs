//! Familiar's own canvas over the page: a transparent surface, the orb and the HUD.

use std::hash::{DefaultHasher, Hash, Hasher};

use spatil_config::SpatilConfig;
use spatil_familiar::frame;
use spatil_familiar::geom::Point;
use spatil_hud::orb::OrbPipeline;
use spatil_hud::render::{HudRenderer, gpu};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use super::{clock, err, open_canvas};
use crate::desk::{self, Clock, Desk, TRAY};

const FRAME_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const FONT: &str = "Noto Sans";
/// Frames that must look the same before the page may stop drawing.
const STILL_FRAMES: u32 = 12;
/// A resting clock's hands move by steps of this many seconds.
const CLOCK_STEP_S: f32 = 5.0;

struct Target {
    frame: wgpu::TextureView,
    depth: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

#[wasm_bindgen]
pub struct FamiliarView {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    hud: HudRenderer,
    orb: OrbPipeline,
    over_page: wgpu::RenderPipeline,
    over_page_layout: wgpu::BindGroupLayout,
    target: Target,
    desk: Desk,
    /// CSS px to one of Familiar's.
    zoom: f32,
    drawn: u64,
    still: u32,
}

/// Reads Familiar's fonts, once; each is a TTF's bytes.
#[wasm_bindgen]
pub fn load_fonts(files: Vec<js_sys::Uint8Array>) {
    spatil_hud::text::load_fonts(files.iter().map(|f| f.to_vec()).collect(), FONT);
}

/// The accents Spatil's settings offer, as JSON `[name, "#RRGGBB"]` pairs.
#[wasm_bindgen]
pub fn accents() -> String {
    serde_json::to_string(&spatil_config::ACCENTS).unwrap_or_default()
}

/// The windows the sample request is about: two to group, and the editor.
#[wasm_bindgen]
pub fn agent_cast() -> Vec<String> {
    desk::cast().to_vec()
}

fn target(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, width: u32, height: u32) -> Target {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("familiar frame"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FRAME_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let frame = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("familiar frame"),
        layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&frame) }],
    });
    Target { frame, depth: gpu::create_depth_view(device, width, height), bind_group }
}

fn over_page(device: &wgpu::Device, format: wgpu::TextureFormat) -> (wgpu::RenderPipeline, wgpu::BindGroupLayout) {
    let shader = device.create_shader_module(wgpu::include_wgsl!("../shaders/over_page.wgsl"));
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("over page"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("over page"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("over page"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(format.into())],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    (pipeline, layout)
}

fn wall_clock() -> Clock {
    let now = js_sys::Date::new_0();
    Clock {
        seconds: (now.get_hours() * 3600 + now.get_minutes() * 60 + now.get_seconds()) as f32 + now.get_milliseconds() as f32 / 1000.0,
        date: (now.get_full_year() as i32, now.get_month() + 1, now.get_date()),
    }
}

#[wasm_bindgen]
impl FamiliarView {
    /// `backend` as for the world's canvas; `canvas` is in device px.
    pub async fn start(canvas: HtmlCanvasElement, backend: String) -> Result<FamiliarView, JsValue> {
        let open = open_canvas(canvas, &backend).await?;
        let caps = open.surface.get_capabilities(&open.adapter);
        let format = caps.formats.first().copied().ok_or_else(|| err("the canvas offers no format"))?.remove_srgb_suffix();
        let alpha = wgpu::CompositeAlphaMode::PreMultiplied;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: open.size.0,
            height: open.size.1,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: if caps.alpha_modes.contains(&alpha) { alpha } else { caps.alpha_modes[0] },
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        open.surface.configure(&open.device, &config);

        let shell = SpatilConfig::default().shell;
        let mut hud = HudRenderer::new(&open.device, &open.queue, FRAME_FORMAT, open.size, 1.0, &shell);
        hud.rgba_icons = true;
        let orb = OrbPipeline::new(&open.device, &open.queue, FRAME_FORMAT);
        let (over_page, over_page_layout) = over_page(&open.device, format);
        let target = target(&open.device, &over_page_layout, open.size.0, open.size.1);
        Ok(Self {
            surface: open.surface,
            config,
            hud,
            orb,
            over_page,
            over_page_layout,
            target,
            desk: Desk::new(),
            zoom: 1.0,
            drawn: 0,
            still: 0,
        })
    }

    /// The canvas in device px, the viewport in CSS px, and how large Familiar draws itself.
    pub fn resize(&mut self, width: u32, height: u32, css_w: f32, css_h: f32, zoom: f32) {
        if width == 0 || height == 0 {
            return;
        }
        (self.config.width, self.config.height) = (width, height);
        self.surface.configure(&self.hud.device, &self.config);
        self.target = target(&self.hud.device, &self.over_page_layout, width, height);
        self.hud.resize(width, height);
        self.zoom = zoom.max(0.1);
        let scale = width as f32 / css_w.max(1.0) * self.zoom;
        self.hud.scale = scale;
        self.upload_tray();
        self.desk.resize(css_w / self.zoom, css_h / self.zoom);
        self.drawn = 0;
    }

    fn upload_tray(&mut self) {
        let icons = TRAY.iter().filter_map(|(key, name)| Some((*key, spatil_hud::icons::markup(name)?)));
        for (key, svg) in icons.chain([("site", desk::SITE_ICON)]) {
            if let Some(icon) = spatil_hud::icons::rasterize(svg, self.hud.scale) {
                self.hud.upload_tray_icon(format!("dest:page:{key}"), icon.width, icon.height, &icon.bgra);
            }
        }
    }

    /// Advances to `now_ms` and draws if anything looks different; false once nothing moves.
    pub fn frame(&mut self, now_ms: f64) -> bool {
        self.desk.set_clock(wall_clock());
        self.desk.tick(now_ms);

        let hud = &mut self.hud;
        hud.panels.clear();
        hud.text_runs.clear();
        hud.segments.clear();
        let familiar = &mut self.desk.familiar;
        familiar.draw(hud, false);
        familiar.publish_hud_text(hud);
        let look = self.fingerprint();
        if look == self.drawn {
            self.still = self.still.saturating_add(1);
        } else if self.draw() {
            self.drawn = look;
            self.still = 0;
        }
        self.still < STILL_FRAMES || self.desk.familiar.waiting()
    }

    /// What the frame looks like, so one that looks the same is not drawn again.
    fn fingerprint(&self) -> u64 {
        let mut hash = DefaultHasher::new();
        if let Some(frame) = &self.desk.familiar.frame {
            let mut frame = frame.clone();
            if frame.ambient <= 0.0 {
                frame.seconds_of_day = (frame.seconds_of_day / CLOCK_STEP_S).floor();
            }
            let uniform = frame::uniform(&frame, &self.desk.familiar.params, [0.0; 2], 1.0);
            bytemuck::bytes_of(&uniform).hash(&mut hash);
        }
        let hud = &self.hud;
        bytemuck::cast_slice::<_, u8>(&hud.panels).hash(&mut hash);
        bytemuck::cast_slice::<_, u8>(&hud.overlay_panels).hash(&mut hash);
        for run in hud.text_runs.iter().chain(&hud.overlay_runs) {
            run.text.hash(&mut hash);
            [run.x, run.y, run.size, run.color[0], run.color[1], run.color[2], run.color[3]].map(f32::to_bits).hash(&mut hash);
        }
        for icon in &hud.tray_layout {
            icon.key.hash(&mut hash);
            icon.rect.map(f32::to_bits).hash(&mut hash);
            icon.alpha.to_bits().hash(&mut hash);
            icon.corners.map(|c| c.map(|p| p.map(f32::to_bits))).hash(&mut hash);
        }
        hash.finish().max(1)
    }

    fn draw(&mut self) -> bool {
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            _ => {
                self.surface.configure(&self.hud.device, &self.config);
                return false;
            }
        };
        let familiar = &self.desk.familiar;
        (self.hud.accent, self.hud.body) = (familiar.params.accent_color, familiar.params.body_color);
        self.hud.shape();
        self.hud.upload();
        if let Some(frame) = &familiar.frame {
            let screen = [self.config.width as f32, self.config.height as f32];
            let uniform = frame::uniform(frame, &familiar.params, screen, self.hud.scale);
            self.hud.queue.write_buffer(&self.orb.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
        }
        let mut encoder = self.hud.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("familiar") });
        {
            let mut pass = gpu::begin_pass(&mut encoder, "familiar", &self.target.frame, &self.target.depth, [0.0; 4]);
            if familiar.frame.is_some() {
                pass.set_pipeline(&self.orb.pipeline);
                pass.set_bind_group(0, &self.orb.uniform_bind_group, &[]);
                pass.draw(0..6, 0..1);
                self.hud.draw(&mut pass);
            }
        }
        {
            let view = texture.texture.create_view(&wgpu::TextureViewDescriptor::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("over page"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.over_page);
            pass.set_bind_group(0, &self.target.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.hud.queue.submit(std::iter::once(encoder.finish()));
        self.hud.queue.present(texture);
        true
    }

    /// What its clicks asked of the page since the last call, as JSON.
    pub fn events(&mut self) -> String {
        serde_json::to_string(&self.desk.take_events()).unwrap_or_default()
    }

    fn point(&self, x: f32, y: f32) -> Point {
        Point::new((x / self.zoom) as f64, (y / self.zoom) as f64)
    }

    pub fn motion(&mut self, x: f32, y: f32) -> bool {
        self.desk.motion(self.point(x, y))
    }

    /// Whether Familiar has anything at this point, without moving its pointer there.
    pub fn hit(&self, x: f32, y: f32) -> bool {
        self.desk.familiar.hud_at(self.point(x, y))
    }

    pub fn press(&mut self, x: f32, y: f32, right: bool) -> bool {
        self.desk.press(self.point(x, y), right)
    }

    pub fn release(&mut self, x: f32, y: f32) -> bool {
        self.desk.release(self.point(x, y))
    }

    pub fn scroll(&mut self, x: f32, y: f32, notches: f32) -> bool {
        self.desk.scroll(self.point(x, y), notches)
    }

    pub fn key(&mut self, key: &str, shift: bool) -> bool {
        self.desk.key(key, shift)
    }

    pub fn open(&mut self) {
        self.desk.open();
    }

    pub fn open_panel(&mut self, name: &str) {
        self.desk.open_panel(name);
    }

    pub fn open_plan(&mut self) {
        self.desk.open_plan();
    }

    pub fn close(&mut self) {
        self.desk.close();
    }

    pub fn expanded(&self) -> bool {
        self.desk.familiar.orb_expanded()
    }

    pub fn notify(&mut self) {
        self.desk.notify();
    }

    pub fn play(&mut self, on: bool) {
        self.desk.play(on);
    }

    pub fn playing(&self) -> bool {
        self.desk.familiar.system.now_playing.is_some()
    }

    pub fn volume_step(&mut self, steps: f32) {
        self.desk.volume_step(steps);
    }

    pub fn play_exchange(&mut self, clipboard: bool) {
        self.desk.play_exchange(clipboard);
    }

    pub fn set_exchange(&mut self, clipboard: bool) {
        self.desk.set_exchange(clipboard);
    }

    pub fn end_exchange(&mut self) {
        self.desk.end_exchange();
    }

    /// The panes the Windows and Map panels show, as JSON.
    pub fn set_windows(&mut self, json: &str) -> Result<(), JsValue> {
        self.desk.set_windows(serde_json::from_str(json).map_err(err)?);
        Ok(())
    }

    pub fn set_aether(&mut self, aether: bool) {
        self.desk.set_aether(aether);
    }

    pub fn set_night_light(&mut self, on: bool) {
        self.desk.familiar.card.night_light = on;
    }

    pub fn set_cut(&mut self, cut: bool) {
        self.desk.cut = cut;
    }

    pub fn set_corner(&mut self, corner: &str) {
        self.desk.set_corner(corner);
    }

    /// Puts the orb's centre here, CSS px, from where it springs to its corner.
    pub fn place_orb(&mut self, x: f32, y: f32) {
        let half = self.desk.familiar.params.size * 0.5;
        let pos = (x / self.zoom - half, y / self.zoom - half);
        self.desk.familiar.place_orb(pos);
    }

    pub fn set_idle(&mut self, idle: bool) {
        self.desk.familiar.idle_for_ms = if idle { f32::MAX } else { 0.0 };
    }

    /// The idle cursor, as `idle_flight` gives it; empty when it isn't flying.
    pub fn flight(&self) -> Vec<f32> {
        self.desk.familiar.flight.map_or(Vec::new(), |f| {
            let hide = f.hide_real_cursor as u8 as f32;
            vec![f.cursor_pos.0 * self.zoom, f.cursor_pos.1 * self.zoom, f.arrow_alpha, f.arrow_angle, f.arrow_shrink, f.hand, hide]
        })
    }

    /// A `spatil.toml`: its accent, clock and springs; empty if it applied, else the error.
    pub fn apply_config(&mut self, toml: &str) -> String {
        match spatil_config::parse(toml) {
            Ok(config) => {
                self.desk.configure(&config);
                String::new()
            }
            Err(e) => e,
        }
    }

    /// Where something of Familiar's is, CSS px, by name; empty if it isn't on show.
    pub fn rect_of(&self, name: &str) -> Vec<f32> {
        self.desk.rect_of(name).map_or(Vec::new(), |r| r.map(|v| v * self.zoom).to_vec())
    }

    /// The compositor's own report of the orb, JSON.
    pub fn report(&self) -> String {
        self.desk.familiar.orb_report().to_string()
    }

    pub fn now() -> f64 {
        clock()
    }
}
