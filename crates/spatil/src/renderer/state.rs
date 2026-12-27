use std::collections::HashMap;
use std::sync::Arc;

use wgpu::{Device, Queue};
use winit::window::Window;

use smithay::backend::allocator::Modifier;
use smithay::reexports::wayland_server::backend::ObjectId;
use spatil_config::{Input, SceneGraph, SceneMode, Shell, SpatilConfig};
use spatil_hud::render::texture::TexturedQuad;
use spatil_hud::render::{HudRenderer, gpu};
use spatil_world::camera::Camera;

use super::backdrop::BackdropPipeline;
use super::cursor::CursorDraw;
use super::dmabuf::{query_dmabuf_modifiers, query_render_node_dev_t};
use super::grid::GridPipeline;
use super::night_light::NightLightPipeline;
use spatil_familiar::frame::OrbFrame;
use spatil_hud::orb::{OrbParams, OrbPipeline};
use super::particles::{self, ParticlePipeline};
use super::pipeline::QuadPipeline;
use super::scene_params::{AetherParams, InteractionParams, StrataParams};
use super::shadow::{ShadowMap, ShadowPipeline};
use super::textures::SurfaceQuad;
use crate::scene::animation::SceneTransition;
use crate::scene::camera_controller::CameraController;
use crate::scene::mode;

/// A layer-shell surface in screen pixels.
pub struct HudQuad {
    /// The output it is drawn on.
    pub output: String,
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
    /// Draw no world: clear to this colour, as the design references' flat backdrop.
    pub flat_backdrop: Option<[f32; 4]>,
    pub quad_pipeline: QuadPipeline,
    pub grid_pipeline: GridPipeline,
    pub particle_pipeline: ParticlePipeline,
    pub particle_instances: wgpu::Buffer,
    /// How many of `particle_instances` there are: the field's count times its spread.
    pub particle_drawn: u32,
    /// The union of every output, in logical pixels: what the shadow map must cover.
    pub world_extent: (u32, u32),
    /// How much wider and taller than the primary's view the particle field is spread.
    pub field_spread: [f32; 2],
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
    pub rotate_pipeline: super::rotate::RotatePipeline,
    #[cfg(feature = "fence-race")]
    pub fence_race: Option<crate::backend::fence_race::FenceRace>,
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
    /// The one eye: the primary output's camera; every other output's is derived from it.
    pub eye: Camera,
    pub camera_controller: CameraController,
    pub scene_mode: SceneMode,
    pub scene_transition: SceneTransition,
    pub pointer_ndc: [f32; 2],
    pub parallax_frozen: bool,
    /// Per output, by name.
    pub backdrop_dim: HashMap<String, f32>,
    /// The idle dim's weight, 0..1: the overlay and the camera's step back.
    pub idle_dim: f32,
    pub focused_surface: Option<ObjectId>,
    /// Under a window dragged in Strata: the foot's x and z, and its top's y.
    pub plumb: Option<[f32; 3]>,
    /// The window a dragged one lines up with in depth.
    pub rim_surface: Option<ObjectId>,
    pub strata: StrataParams,
    pub aether: AetherParams,
    pub interaction: InteractionParams,
    pub quads: Vec<(ObjectId, SurfaceQuad)>,
    pub dmabuf_textures: HashMap<ObjectId, (wgpu::Texture, u32, u32, [f32; 2], bool)>,
    pub main_device_id: Option<u64>,
    pub dmabuf_modifiers: Vec<Modifier>,
    /// The colour format every pipeline renders into.
    pub format: wgpu::TextureFormat,
    pub adapter_name: String,
}

/// The first nested window's swapchain, and what later windows need to make their own.
pub struct NestedSwapchain {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub surface: wgpu::Surface<'static>,
    pub config: wgpu::SurfaceConfiguration,
}

/// `gpu` on a device that can also export semaphores.
#[cfg(feature = "fence-race")]
fn with_exporter(gpu: gpu::WindowGpu) -> (gpu::WindowGpu, crate::backend::scanout_fence::FenceExporter) {
    let (device, queue, exporter) =
        crate::backend::scanout_fence::open_device(&gpu.adapter, device_features(&gpu.adapter)).expect("fence race");
    let size = (gpu.config.width, gpu.config.height);
    let config = gpu::configure_surface(&gpu.surface, &gpu.adapter, &device, size);
    (gpu::WindowGpu { device, queue, config, ..gpu }, exporter)
}

impl WgpuState {
    /// Winit backend: builds the instance + swapchain surface and hands the
    /// configured `wgpu::Surface` back so the backend owns acquire/present.
    pub async fn new_winit(window: Arc<Window>, config: &SpatilConfig) -> (Self, NestedSwapchain) {
        let size = window.inner_size();
        let gpu = gpu::open_window(window, (size.width, size.height), device_features).await;
        #[cfg(feature = "fence-race")]
        let (gpu, exporter) = with_exporter(gpu);
        #[cfg_attr(not(feature = "fence-race"), allow(unused_mut))]
        let mut state = Self::from_device(
            gpu.device,
            gpu.queue,
            &gpu.adapter,
            gpu.config.format,
            gpu.config.width,
            gpu.config.height,
            config,
        );
        #[cfg(feature = "fence-race")]
        {
            use crate::backend::fence_race::FenceRace;
            state.fence_race = Some(FenceRace::start(state.device.clone(), state.queue.clone(), exporter));
        }
        let swapchain =
            NestedSwapchain { instance: gpu.instance, adapter: gpu.adapter, surface: gpu.surface, config: gpu.config };
        (state, swapchain)
    }

    /// A swapchain for one more nested window, on the same device.
    pub fn nested_surface(
        &self,
        instance: &wgpu::Instance,
        adapter: &wgpu::Adapter,
        window: Arc<Window>,
    ) -> Result<(wgpu::Surface<'static>, wgpu::SurfaceConfiguration), String> {
        let size = window.inner_size();
        let surface = instance.create_surface(window).map_err(|e| e.to_string())?;
        let config = gpu::configure_surface(&surface, adapter, &self.device, (size.width, size.height));
        if config.format != self.format {
            return Err(format!("the window's surface is {:?}, not {:?}", config.format, self.format));
        }
        Ok((surface, config))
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
        let scene = &config.scene_graph;
        let scene_mode = scene.scene_mode();
        let strata = StrataParams::from_config(&scene.strata);
        let aether = AetherParams::from_config(&scene.aether);
        let interaction = InteractionParams::from_config(&config.input);

        let hud = HudRenderer::new(&device, &queue, format, (width, height), 1.0, &config.shell);
        let quad_pipeline = QuadPipeline::new(&device, format, &hud.quads);
        let shadow_pipeline = ShadowPipeline::new(&device);
        let shadow_map = ShadowMap::new(&device, scene.strata.shadow_map_size);
        let grid_pipeline = GridPipeline::new(&device, format, &shadow_map);
        let particle_pipeline = ParticlePipeline::new(&device, format);
        let backdrop_pipeline = BackdropPipeline::new(&device, format);
        let idle_backdrop = BackdropPipeline::new(&device, format);
        let orb_pipeline = OrbPipeline::new(&device, &queue, format);
        let night_light_pipeline = NightLightPipeline::new(&device, format);
        let rotate_pipeline = super::rotate::RotatePipeline::new(&device, format);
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
            quad_pipeline,
            grid_pipeline,
            particle_pipeline,
            particle_instances,
            particle_drawn: aether.particle_count,
            world_extent: (width, height),
            field_spread: [1.0, 1.0],
            shadow_pipeline,
            shadow_map,
            backdrop_pipeline,
            idle_backdrop,
            hud_layout: Vec::new(),
            orb_pipeline,
            orb: OrbParams::from_config(&config.shell),
            orb_frame: None,
            night_light_pipeline,
            rotate_pipeline,
            #[cfg(feature = "fence-race")]
            fence_race: None,
            night_light: [1.0; 3],
            cursor_draw: None,
            cursor_plane_draw: None,
            cursor_images: HashMap::new(),
            flat_backdrop: None,
            hud,
            eye: camera,
            camera_controller: CameraController::default(),
            scene_mode,
            scene_transition: SceneTransition::idle(),
            pointer_ndc: [0.0, 0.0],
            parallax_frozen: false,
            backdrop_dim: HashMap::new(),
            idle_dim: 0.0,
            focused_surface: None,
            plumb: None,
            rim_surface: None,
            strata,
            aether,
            interaction,
            quads: Vec::new(),
            dmabuf_textures: HashMap::new(),
            main_device_id,
            dmabuf_modifiers,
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
        let regenerate = self.aether.particle_count != aether.particle_count || self.aether.field != aether.field;
        self.aether = aether;
        if regenerate {
            self.regenerate_particles();
        }

        let mut camera = self.eye;
        self.frame_for(&mut camera, self.scene_mode);
        self.eye = camera;
    }

    /// The field over every output: as many stars per unit of sky as on one screen.
    fn regenerate_particles(&mut self) {
        let [sx, sy] = self.field_spread;
        let count = (self.aether.particle_count as f32 * sx * sy).round() as u32;
        let positions = particles::generate_particles(count, self.aether.field[0] * sx, self.aether.field[1] * sy, self.aether.field[2]);
        self.particle_instances = particles::instance_buffer(&self.device, &positions);
        self.particle_drawn = count;
    }

    /// The outputs' union and the primary, in logical pixels: shadows and the particle field
    /// cover every screen, not only the primary's.
    pub fn set_world_extent(&mut self, union: (u32, u32), primary: (u32, u32)) {
        self.world_extent = union;
        // Quarter steps, so a small resize doesn't reshuffle the stars.
        let spread = |u: u32, p: u32| ((u as f32 / p.max(1) as f32).max(1.0) * 4.0).ceil() / 4.0;
        let spread = [spread(union.0, primary.0), spread(union.1, primary.1)];
        if spread != self.field_spread {
            self.field_spread = spread;
            self.regenerate_particles();
        }
    }

    /// The HUD's space is the output Familiar lives on.
    pub fn set_hud_size(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.hud.resize(width, height);
        }
    }
}
