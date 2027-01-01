use std::collections::HashMap;
use std::sync::Arc;

use cgmath::Vector3;
use wgpu::{Device, Queue};
use winit::window::Window;

use smithay::backend::allocator::Modifier;
use smithay::reexports::wayland_server::backend::ObjectId;
use spatil_config::{Input, SceneGraph, SceneMode, ShellConfig, SpatilConfig};
use spatil_hud::render::texture::TexturedQuad;
use spatil_hud::render::{HudContents, HudRenderer, gpu};
use spatil_hud::tone::Look;
use spatil_world::body::{Body, Family, Pose};
use spatil_world::camera::Camera;
use spatil_world::mode;

use super::textures::Choice;
use super::backdrop::BackdropPipeline;
use super::cursor::CursorDraw;
use super::dmabuf::{query_dmabuf_modifiers, query_render_node_dev_t};
use super::grid::GridPipeline;
use super::night_light::NightLightPipeline;
use spatil_shell::frame::OrbFrame;
use spatil_hud::gap_line::{GapLine, GapLinePipeline, LINES};
use spatil_hud::orb::{OrbParams, OrbPipeline};
use super::particles::{self, ParticlePipeline};
use super::pipeline::QuadPipeline;
use super::scenery::Scenery;
use super::scene_params::{AetherParams, InteractionParams, StrataParams};
use super::shadow::{ShadowMap, ShadowPipeline};
use super::textures::SurfaceQuad;
use crate::scene::WORLD_SCALE;
use crate::scene::animation::SceneTransition;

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

/// A shutdown, as the world shows it.
#[derive(Default)]
pub struct Farewell {
    /// How dark the world is round the windows that stay.
    pub dim: f32,
    pub lit: Vec<ObjectId>,
    /// How dark everything is, those too.
    pub dark: f32,
}

pub struct WgpuState {
    pub device: Device,
    pub queue: Queue,
    /// Draw no world: clear to this colour, as the design references' flat backdrop.
    pub flat_backdrop: Option<[f32; 4]>,
    /// How much larger names in the world are drawn.
    pub larger: f32,
    pub quad_pipeline: QuadPipeline,
    pub grid_pipeline: GridPipeline,
    pub particle_pipeline: ParticlePipeline,
    pub particle_instances: wgpu::Buffer,
    /// How many of `particle_instances` there are.
    pub particle_drawn: u32,
    /// The union of every output, in logical pixels: what the shadow map must cover.
    pub world_extent: (u32, u32),
    /// The primary's height in world units: a window as tall as this fills it.
    pub primary_height: f32,
    pub shadow_pipeline: ShadowPipeline,
    pub shadow_map: ShadowMap,
    /// Constellations and villages' names.
    pub scenery: Scenery,
    pub backdrop_pipeline: BackdropPipeline,
    /// The idle dim's own copy, so it can draw in the same pass as a modal's dim.
    pub idle_backdrop: BackdropPipeline,
    /// What a fade covers the world with.
    pub veil: BackdropPipeline,
    /// Layer-shell surfaces in screen pixels, back-to-front.
    pub hud_layout: Vec<HudQuad>,
    pub orb_pipeline: OrbPipeline,
    pub orb: OrbParams,
    pub orb_frame: Option<OrbFrame>,
    /// What only the HUD's own monitor shows, in place of `hud`'s contents and `orb_frame`.
    pub(crate) private: Option<(HudContents, OrbFrame)>,
    pub gap_line_pipeline: GapLinePipeline,
    /// The timer's line, and the orb's rim over it.
    pub gap_lines: [Option<GapLine>; LINES],
    pub night_light_pipeline: NightLightPipeline,
    pub rotate_pipeline: super::rotate::RotatePipeline,
    pub magnifier_pipeline: super::magnifier::MagnifierPipeline,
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
    /// The shell's surfaces: panels, icons and text.
    pub hud: HudRenderer,
    /// The one eye: the primary output's camera; every other output's is derived from it.
    pub eye: Camera,
    /// Where you are; `eye` is posed from it every frame.
    pub body: Body,
    pub scene_mode: SceneMode,
    pub scene_transition: SceneTransition,
    /// Per output, by name.
    pub backdrop_dim: HashMap<String, f32>,
    /// The idle dim's weight, 0..1: the overlay and the eye's step back.
    pub idle_dim: f32,
    /// The app drawer's monitor, and how dark everything behind it is.
    pub drawer_dim: (String, f32),
    /// The computer is shutting down.
    pub farewell: Farewell,
    pub farewell_backdrop: BackdropPipeline,
    pub focused_surface: Option<ObjectId>,
    /// The window lit up while you choose one, and its name.
    pub choice: Option<(Choice, TexturedQuad)>,
    pub choosing: bool,
    /// A screen that shows this picture instead of the world.
    pub frozen: Option<(String, wgpu::Texture)>,
    /// How far the others are dimmed for it, 0..1.
    pub choice_dim: f32,
    pub strata: StrataParams,
    pub aether: AetherParams,
    pub interaction: InteractionParams,
    pub quads: Vec<(ObjectId, SurfaceQuad)>,
    /// The label on the back of each window that has been seen from behind.
    pub backs: Vec<(ObjectId, TexturedQuad)>,
    /// What stands where a picked app's window is about to.
    pub waiting: Vec<super::WaitingPanel>,
    /// On the windows of apps that don't answer.
    pub(super) frozen_lines: Vec<super::FrozenLine>,
    pub flying_icon: Option<super::FlyingIcon>,
    pub(super) unsent: super::textures::Unsent,
    pub dmabuf_textures: HashMap<ObjectId, (wgpu::Texture, u32, u32, [f32; 2], bool)>,
    pub main_device_id: Option<u64>,
    pub dmabuf_modifiers: Vec<Modifier>,
    /// Those an app's buffer may have for a capture to be drawn into it; empty: shared memory only.
    pub draw_modifiers: Vec<Modifier>,
    pub flat_pipeline: super::picture::FlatPipeline,
    /// The colour format every pipeline renders into.
    pub format: wgpu::TextureFormat,
    pub adapter_name: String,
}

/// How you get about in `mode`.
pub(super) fn family_of(mode: SceneMode, floor: f32, primary_height: f32) -> Family {
    match mode {
        SceneMode::Strata => Family::ground(floor, primary_height),
        SceneMode::Aether => Family::Open,
    }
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
        Look::from_config(config).wear();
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
        let scenery = Scenery::new(&device, format);
        let backdrop_pipeline = BackdropPipeline::new(&device, format);
        let idle_backdrop = BackdropPipeline::new(&device, format);
        let farewell_backdrop = BackdropPipeline::new(&device, format);
        let veil = BackdropPipeline::new(&device, format);
        let orb_pipeline = OrbPipeline::new(&device, &queue, format);
        let gap_line_pipeline = GapLinePipeline::new(&device, format);
        let night_light_pipeline = NightLightPipeline::new(&device, format);
        let rotate_pipeline = super::rotate::RotatePipeline::new(&device, format);
        let magnifier_pipeline = super::magnifier::MagnifierPipeline::new(&device, format);
        let particle_positions = particles::generate_surrounding(
            aether.particle_count,
            aether.field[0],
            aether.field[1],
            aether.field[2],
        );
        let particle_instances = particles::instance_buffer(&device, &particle_positions);
        let mut camera = Camera::new(width as f32 / height as f32);
        let primary_height = height as f32 / WORLD_SCALE;
        let working_distance = mode::fit_distance(camera.fovy, primary_height, 1.0);
        let eye_height = family_of(scene_mode, strata.grid_level, primary_height).eye_height();
        let mut body = Body::new(Pose::new(Vector3::new(0.0, eye_height, working_distance), 0.0, 0.0));
        body.set_flight(config.animation.travel_ms / 1000.0);
        body.pose().aim(&mut camera, working_distance);

        let main_device_id = query_render_node_dev_t(adapter);
        let dmabuf_modifiers = query_dmabuf_modifiers(adapter);
        let draw_modifiers = super::picture::draw_modifiers(adapter, format, &dmabuf_modifiers);
        let flat_pipeline = super::picture::FlatPipeline::new(&device, format, &hud.quads);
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
            particle_drawn: particle_positions.len() as u32,
            world_extent: (width, height),
            primary_height,
            shadow_pipeline,
            shadow_map,
            scenery,
            backdrop_pipeline,
            idle_backdrop,
            veil,
            hud_layout: Vec::new(),
            orb_pipeline,
            orb: OrbParams::from_config(&config.shell),
            orb_frame: None,
            private: None,
            gap_line_pipeline,
            gap_lines: [None; LINES],
            night_light_pipeline,
            rotate_pipeline,
            magnifier_pipeline,
            #[cfg(feature = "fence-race")]
            fence_race: None,
            night_light: [1.0; 3],
            cursor_draw: None,
            cursor_plane_draw: None,
            cursor_images: HashMap::new(),
            flat_backdrop: None,
            larger: config.seeing.size,
            hud,
            eye: camera,
            body,
            scene_mode,
            scene_transition: SceneTransition::idle(),
            backdrop_dim: HashMap::new(),
            idle_dim: 0.0,
            drawer_dim: Default::default(),
            farewell: Farewell::default(),
            farewell_backdrop,
            focused_surface: None,
            choice: None,
            choosing: false,
            frozen: None,
            choice_dim: 0.0,
            strata,
            aether,
            interaction,
            quads: Vec::new(),
            backs: Vec::new(),
            waiting: Vec::new(),
            frozen_lines: Vec::new(),
            flying_icon: None,
            unsent: Default::default(),
            dmabuf_textures: HashMap::new(),
            main_device_id,
            dmabuf_modifiers,
            draw_modifiers,
            flat_pipeline,
            format,
            adapter_name: adapter.get_info().name,
        }
    }

    pub fn apply_scene_config(
        &mut self,
        scene: &SceneGraph,
        input: &Input,
        shell: &ShellConfig,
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
    }

    fn regenerate_particles(&mut self) {
        let [w, h, d] = self.aether.field;
        let positions = particles::generate_surrounding(self.aether.particle_count, w, h, d);
        self.particle_instances = particles::instance_buffer(&self.device, &positions);
        self.particle_drawn = positions.len() as u32;
    }

    /// The outputs' union and the primary, in logical pixels: shadows cover every screen, and
    /// the primary's height sets yours.
    pub fn set_world_extent(&mut self, union: (u32, u32), primary: (u32, u32)) {
        self.world_extent = union;
        let height = primary.1.max(1) as f32 / WORLD_SCALE;
        self.primary_height = height;
    }

    /// The HUD's space is the output the shell lives on.
    pub fn set_hud_size(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.hud.resize(width, height);
        }
    }
}
