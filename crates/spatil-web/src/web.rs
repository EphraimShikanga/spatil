//! The page's side: the canvas and the GPU, one frame per call, and the console.

use spatil_config::SpatilConfig;
use spatil_hud::frame::HudFrame;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::console::{self, Reply};
use crate::render::Renderer;
use crate::scene::Scene;

#[wasm_bindgen]
pub struct Spatil {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    view_format: wgpu::TextureFormat,
    renderer: Renderer,
    scene: Scene,
    dpr: f32,
    last_ms: Option<f64>,
    backend: String,
    adapter: String,
}

fn err(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

#[wasm_bindgen]
impl Spatil {
    /// `backend` is "webgpu", "webgl", or anything else for WebGPU where the browser has it.
    /// `fonts` are TTF files; the first family becomes `sans-serif`. `hud` is a HUD frame's
    /// JSON, or empty for none.
    pub async fn start(canvas: HtmlCanvasElement, backend: String, fonts: Vec<js_sys::Uint8Array>, hud: String, dpr: f32) -> Result<Spatil, JsValue> {
        console_error_panic_hook::set_once();
        spatil_hud::text::load_fonts(fonts.iter().map(|f| f.to_vec()).collect(), "Noto Sans");

        let backends = match backend.as_str() {
            "webgl" => wgpu::Backends::GL,
            "webgpu" => wgpu::Backends::BROWSER_WEBGPU,
            _ => wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL,
        };
        let instance = wgpu::util::new_instance_with_webgpu_detection(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        })
        .await;
        let (width, height) = (canvas.width().max(1), canvas.height().max(1));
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
        let info = adapter.get_info();
        let limits = match info.backend {
            wgpu::Backend::Gl => wgpu::Limits::downlevel_webgl2_defaults(),
            _ => wgpu::Limits::default(),
        }
        .using_resolution(adapter.limits());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor { label: None, required_limits: limits, ..Default::default() })
            .await
            .map_err(err)?;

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

        let config_file = SpatilConfig::default();
        let scene = Scene::new(&config_file);
        let mut renderer = Renderer::new(device, queue, view_format, (width, height), &scene);
        if !hud.is_empty() {
            let frame: HudFrame = serde_json::from_str(&hud).map_err(err)?;
            renderer.set_hud(&frame, &config_file.shell);
        }
        Ok(Spatil {
            surface,
            config,
            view_format,
            renderer,
            scene,
            dpr,
            last_ms: None,
            backend: format!("{:?}", info.backend),
            adapter: if info.name.is_empty() { info.driver } else { info.name },
        })
    }

    /// Advances the springs to `now_ms` and draws; false once nothing moves.
    pub fn frame(&mut self, now_ms: f64) -> bool {
        let dt = self.last_ms.map_or(1000.0 / 60.0, |last| (now_ms - last) as f32);
        let moving = self.scene.tick(dt);
        self.last_ms = moving.then_some(now_ms);
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            _ => {
                self.surface.configure(&self.renderer.device, &self.config);
                return true;
            }
        };
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor { format: Some(self.view_format), ..Default::default() });
        self.renderer.render(&self.scene, &view, self.dpr);
        self.renderer.queue.present(texture);
        moving
    }

    pub fn resize(&mut self, width: u32, height: u32, dpr: f32) {
        if width == 0 || height == 0 {
            return;
        }
        self.dpr = dpr;
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.renderer.device, &self.config);
        self.renderer.resize(width, height);
    }

    /// One console line; the reply as JSON: `{"ok":true}`, the event, or `{"error":"…"}`.
    pub fn console(&mut self, line: &str) -> String {
        match console::run(&mut self.scene, line) {
            Reply::Done => r#"{"ok":true}"#.to_string(),
            Reply::Event(json) => json,
            Reply::Error(message) => serde_json::json!({ "error": message }).to_string(),
        }
    }

    pub fn backend(&self) -> String {
        self.backend.clone()
    }

    pub fn adapter(&self) -> String {
        self.adapter.clone()
    }
}
