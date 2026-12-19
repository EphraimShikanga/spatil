use std::collections::HashMap;
use std::sync::Arc;

use wgpu::{Device, Queue};
use winit::window::Window;

use smithay::backend::allocator::Modifier;
use smithay::reexports::wayland_server::backend::ObjectId;
use spatil_config::{Input, SceneGraph, SceneMode, Shell, SpatilConfig};
use spatil_hud::render::texture::TexturedQuad;
use spatil_hud::render::{HudRenderer, gpu};

use super::backdrop::BackdropPipeline;
use super::cursor::CursorDraw;
use super::dmabuf::{query_dmabuf_modifiers, query_render_node_dev_t};
use super::frame::FrameDraw;
use super::grid::GridPipeline;
use super::lock::LockView;
use super::night_light::NightLightPipeline;
use spatil_familiar::frame::OrbFrame;
use spatil_hud::orb::{OrbParams, OrbPipeline};
use super::particles::{self, ParticlePipeline};
use super::pipeline::{Camera, QuadPipeline};
use super::scene_params::{AetherParams, InteractionParams, StrataParams};
use super::shadow::{ShadowMap, ShadowPipeline};
use super::textures::SurfaceQuad;
use crate::scene::animation::SceneTransition;
use crate::scene::camera_controller::CameraController;
use crate::scene::mode;

/// A layer-shell surface in screen pixels.
pub struct HudQuad {
    pub id: ObjectId,
    pub rect: [f32; 4],
}

/// The optional features the compositor wants of `adapter`.
pub(crate) fn device_features(adapter: &wgpu::Adapter) -> wgpu::Features {
    if adapter
        .features()
        .contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF)
    {
        wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF
    } else {
        tracing::warn!(
            "adapter does not support VULKAN_EXTERNAL_MEMORY_DMA_BUF -- dmabuf import will be unavailable"
        );
        wgpu::Features::empty()
    }
}

pub struct WgpuState {
    pub device: Device,
    pub queue: Queue,
    pub width: u32,
    pub height: u32,
    /// Draw no world: clear to this colour, as the design references' flat backdrop.
    pub flat_backdrop: Option<[f32; 4]>,
    pub depth_texture_view: wgpu::TextureView,
    pub quad_pipeline: QuadPipeline,
    pub grid_pipeline: GridPipeline,
    pub particle_pipeline: ParticlePipeline,
    pub particle_instances: wgpu::Buffer,
    pub shadow_pipeline: ShadowPipeline,
    pub shadow_map: ShadowMap,
    pub backdrop_pipeline: BackdropPipeline,
    /// The idle dim's own copy, so it can draw in the same pass as a modal's dim.
    pub idle_backdrop: BackdropPipeline,
    /// Layer-shell surfaces in screen pixels, back-to-front.
    pub hud_layout: Vec<HudQuad>,
    pub orb_pipeline: OrbPipeline,
    pub orb: OrbParams,
    pub orb_frame: Option<OrbFrame>,
    pub night_light_pipeline: NightLightPipeline,
    /// The linear-light multiplier the last pass applies; white skips it.
    pub night_light: [f32; 3],
    /// The cursor as a HUD quad, drawn last; `None` while the plane shows it, or nothing does.
    pub cursor_draw: Option<CursorDraw>,
    /// What the cursor plane shows, as the same quad, for frame captures.
    pub cursor_plane_draw: Option<CursorDraw>,
    /// Theme frames by `SpatilState`'s key; dropped when the theme changes.
    pub cursor_images: HashMap<String, TexturedQuad>,
    /// Familiar's surfaces: panels, icons and text.
    pub hud: HudRenderer,
    pub camera: Camera,
    pub camera_controller: CameraController,
    pub scene_mode: SceneMode,
    pub scene_transition: SceneTransition,
    pub pointer_ndc: [f32; 2],
    pub parallax_frozen: bool,
    pub backdrop_dim: f32,
    /// The idle dim's weight, 0..1: the overlay and the camera's step back.
    pub idle_dim: f32,
    /// Every output is off: frames are black, with no cursor.
    pub output_off: bool,
    pub focused_surface: Option<ObjectId>,
    pub strata: StrataParams,
    pub aether: AetherParams,
    pub interaction: InteractionParams,
    pub quads: Vec<(ObjectId, SurfaceQuad)>,
    pub dmabuf_textures: HashMap<ObjectId, (wgpu::Texture, u32, u32, [f32; 2], bool)>,
    pub main_device_id: Option<u64>,
    pub dmabuf_modifiers: Vec<Modifier>,
    /// Set while the session is locked: draw only this (state/lock.rs).
    pub lock_view: Option<LockView>,
    pub last_frame: FrameDraw,
    /// The colour format every pipeline renders into.
    pub format: wgpu::TextureFormat,
    pub adapter_name: String,
}

impl WgpuState {
    /// Winit backend: builds the instance + swapchain surface and hands the
    /// configured `wgpu::Surface` back so the backend owns acquire/present.
    pub async fn new_winit(
        window: Arc<Window>,
        config: &SpatilConfig,
    ) -> (Self, wgpu::Surface<'static>, wgpu::SurfaceConfiguration) {
        let size = window.inner_size();
        let gpu = gpu::open_window(window, (size.width, size.height), device_features).await;
        let state = Self::from_device(
            gpu.device,
            gpu.queue,
            &gpu.adapter,
            gpu.config.format,
            gpu.config.width,
            gpu.config.height,
            config,
        );
        (state, gpu.surface, gpu.config)
    }

    /// Shared render-state construction from an already-created device/queue
    /// (winit swapchain or headless DRM adapter).
    pub(crate) fn from_device(
        device: Device,
        queue: Queue,
        adapter: &wgpu::Adapter,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        config: &SpatilConfig,
    ) -> Self {
        let depth_texture_view = gpu::create_depth_view(&device, width, height);

        let scene = &config.scene_graph;
        let scene_mode = scene.scene_mode();
        let strata = StrataParams::from_config(&scene.strata);
        let aether = AetherParams::from_config(&scene.aether);
        let interaction = InteractionParams::from_config(&config.input);

        let hud = HudRenderer::new(&device, &queue, format, (width, height), config.output.scale.max(1) as f32, &config.shell);
        let quad_pipeline = QuadPipeline::new(&device, format, &hud.quads);
        let shadow_pipeline = ShadowPipeline::new(&device);
        let shadow_map = ShadowMap::new(&device, scene.strata.shadow_map_size);
        let grid_pipeline = GridPipeline::new(&device, format, &shadow_map);
        let particle_pipeline = ParticlePipeline::new(&device, format);
        let backdrop_pipeline = BackdropPipeline::new(&device, format);
        let idle_backdrop = BackdropPipeline::new(&device, format);
        let orb_pipeline = OrbPipeline::new(&device, &queue, format);
        let night_light_pipeline = NightLightPipeline::new(&device, format);
        let particle_positions = particles::generate_particles(
            aether.particle_count,
            aether.field[0],
            aether.field[1],
            aether.field[2],
        );
        let particle_instances = particles::instance_buffer(&device, &particle_positions);
        let mut camera = Camera::new(width as f32 / height as f32);
        mode::frame_camera(scene_mode, &mut camera, &strata.camera_framing());

        let main_device_id = query_render_node_dev_t(adapter);
        let dmabuf_modifiers = query_dmabuf_modifiers(adapter);
        match main_device_id {
            Some(dev) => tracing::info!(
                "adapter DRM render node: dev_t {}:{}",
                (dev >> 8) & 0xfff,
                dev & 0xff | ((dev >> 12) & !0xff)
            ),
            None => tracing::warn!(
                "could not query adapter's DRM render node (VK_EXT_physical_device_drm); \
                 dmabuf v4 feedback unavailable, falling back to v3"
            ),
        }

        Self {
            device,
            queue,
            width,
            height,
            depth_texture_view,
            quad_pipeline,
            grid_pipeline,
            particle_pipeline,
            particle_instances,
            shadow_pipeline,
            shadow_map,
            backdrop_pipeline,
            idle_backdrop,
            hud_layout: Vec::new(),
            orb_pipeline,
            orb: OrbParams::from_config(&config.shell),
            orb_frame: None,
            night_light_pipeline,
            night_light: [1.0; 3],
            cursor_draw: None,
            cursor_plane_draw: None,
            cursor_images: HashMap::new(),
            flat_backdrop: None,
            hud,
            camera,
            camera_controller: CameraController::default(),
            scene_mode,
            scene_transition: SceneTransition::idle(),
            pointer_ndc: [0.0, 0.0],
            parallax_frozen: false,
            backdrop_dim: 0.0,
            idle_dim: 0.0,
            output_off: false,
            focused_surface: None,
            strata,
            aether,
            interaction,
            quads: Vec::new(),
            dmabuf_textures: HashMap::new(),
            main_device_id,
            dmabuf_modifiers,
            lock_view: None,
            last_frame: FrameDraw::default(),
            format,
            adapter_name: adapter.get_info().name,
        }
    }

    pub fn apply_scene_config(
        &mut self,
        scene: &SceneGraph,
        input: &Input,
        shell: &Shell,
    ) {
        self.scene_mode = scene.scene_mode();
        self.strata = StrataParams::from_config(&scene.strata);
        self.interaction = InteractionParams::from_config(input);
        self.orb = OrbParams::from_config(shell);

        // Regenerate the point cloud only when its shape changed, so unrelated
        // edits don't reshuffle the stars.
        let aether = AetherParams::from_config(&scene.aether);
        if self.aether.particle_count != aether.particle_count || self.aether.field != aether.field {
            let positions = particles::generate_particles(
                aether.particle_count,
                aether.field[0],
                aether.field[1],
                aether.field[2],
            );
            self.particle_instances = particles::instance_buffer(&self.device, &positions);
        }
        self.aether = aether;

        let mut camera = self.camera;
        self.frame_for(&mut camera, self.scene_mode);
        self.camera = camera;
    }

    /// Resizes the render targets (winit resize / DRM mode-set): reallocates depth
    /// and updates the projection aspect. The backend reconfigures its own swapchain.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.width = width;
            self.height = height;
            self.depth_texture_view = gpu::create_depth_view(&self.device, width, height);
            self.hud.resize(width, height);
            self.camera.set_aspect(width as f32 / height as f32);
        }
    }
}
