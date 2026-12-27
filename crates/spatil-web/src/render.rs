//! Draws what the canvas owns: the floor and its fog, the panes' shadows, Aether's particles, and a world.

use cgmath::{InnerSpace, Matrix4, SquareMatrix, Vector3};
use spatil_config::parse_hex_color;
use spatil_hud::render::gpu;
use spatil_hud::render::quad::{QuadPass, QuadUniform};
use spatil_hud::world::tidewater::{TidewaterPipeline, TidewaterUniform};
use spatil_hud::world::grid::{GridPipeline, GridUniform};
use spatil_hud::world::particles::{self, ParticlePipeline, ParticleUniform};
use spatil_hud::world::pipeline::light_view_projection;
use spatil_hud::world::shadow::{LightUniform, ShadowMap, ShadowPipeline};

use crate::scene::Scene;

/// The floor drawn by the shadow map: about a chapter's width around the camera.
const SHADOW_RADIUS: f32 = 2.4;
/// A floor that never ends along the track.
const GRID_EXTENT: f32 = 1.0e4;
/// The site draws Aether's particles as 1–3 px dots, a tenth of the compositor's at this scale.
const PARTICLE_SCALE: f32 = 0.1;

struct Caster {
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

pub struct Renderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    depth: wgpu::TextureView,
    size: (u32, u32),
    quads: QuadPass,
    shadow_map: ShadowMap,
    shadow: ShadowPipeline,
    grid: GridPipeline,
    particles: ParticlePipeline,
    pub tidewater: TidewaterPipeline,
    particle_instances: wgpu::Buffer,
    particle_count: u32,
    particle_field: [f32; 3],
    casters: Vec<Caster>,
}

impl Renderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat, size: (u32, u32), scene: &Scene) -> Self {
        let quads = QuadPass::new(&device, format);
        let shadow_map = ShadowMap::new(&device, scene.look.strata.shadow_map_size.clamp(512, 2048));
        let shadow = ShadowPipeline::new(&device);
        let grid = GridPipeline::new(&device, format, &shadow_map);
        let particles = ParticlePipeline::new(&device, format);
        let tidewater = TidewaterPipeline::new(&device, format);
        let casters = (0..scene.panes.len())
            .map(|_| {
                let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("pane shadow uniform"),
                    size: std::mem::size_of::<QuadUniform>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("pane shadow bind group"),
                    layout: &shadow.quad_bind_group_layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
                });
                Caster { uniform, bind_group }
            })
            .collect();
        let depth = gpu::create_depth_view(&device, size.0, size.1);
        let mut renderer = Self {
            particle_instances: particles::instance_buffer(&device, &[[0.0; 3]]),
            particle_count: 0,
            particle_field: [0.0; 3],
            device,
            queue,
            depth,
            size,
            quads,
            shadow_map,
            shadow,
            grid,
            particles,
            tidewater,
            casters,
        };
        renderer.sync_particles(scene);
        renderer
    }

    fn sync_particles(&mut self, scene: &Scene) {
        let a = &scene.look.aether;
        let field = [a.field_width, a.field_height, a.field_depth];
        let count = a.particle_count.min(20_000);
        if count != self.particle_count || field != self.particle_field {
            let positions = particles::generate_particles(count.max(1), field[0], field[1], field[2]);
            self.particle_instances = particles::instance_buffer(&self.device, &positions);
            self.particle_count = count;
            self.particle_field = field;
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if (width, height) != self.size && width > 0 && height > 0 {
            self.size = (width, height);
            self.depth = gpu::create_depth_view(&self.device, width, height);
        }
    }

    pub fn render(&mut self, scene: &Scene, view: &wgpu::TextureView) {
        self.sync_particles(scene);
        let pose = scene.pose();
        let view_proj = scene.view_proj();
        let inv_view_proj = view_proj.invert().unwrap_or_else(Matrix4::identity);
        let eye = Vector3::from(pose.eye);
        let flat = Vector3::new(pose.forward().x, 0.0, pose.forward().z);
        let ahead = if flat.magnitude2() > 1e-6 { flat.normalize() } else { -Vector3::unit_z() };
        let centre = Vector3::new(eye.x, 0.0, eye.z) + ahead * 1.8;
        let light = light_view_projection(scene.look.strata.light_position, SHADOW_RADIUS) * Matrix4::from_translation(-centre);

        let aether = scene.aether();
        let (s, a) = (&scene.look.strata, &scene.look.aether);
        let mix = |x: [f32; 4], y: [f32; 4]| [0, 1, 2, 3].map(|i| x[i] + (y[i] - x[i]) * aether);
        let void = mix(parse_hex_color(&s.void_color), parse_hex_color(&a.void_color));
        let world = scene.tidewater_frame();
        let world_mix = world.map_or(0.0, |w| w.opacity);
        let shadows = scene.shadows && s.enable_shadows && aether < 0.5 && world_mix < 1.0;

        let mut casting = Vec::new();
        if shadows {
            for i in 0..scene.panes.len() {
                if scene.casts(i) {
                    let model = scene.model(i);
                    let uniform = QuadUniform {
                        mvp: (light * model).into(),
                        model: model.into(),
                        uv_scale: [1.0, 1.0],
                        alpha: 1.0,
                        border_width: 0.0,
                        tint: [0.0; 4],
                        border_color: [0.0; 4],
                        surface_alpha: 0.0,
                        rim: 0.0,
                        uv_offset: [0.0, 0.0],
                    };
                    self.queue.write_buffer(&self.casters[i].uniform, 0, bytemuck::cast_slice(&[uniform]));
                    casting.push(i);
                }
            }
        }
        self.queue.write_buffer(&self.shadow.light_uniform_buffer, 0, bytemuck::cast_slice(&[LightUniform { view_proj: light.into() }]));
        self.queue.write_buffer(
            &self.grid.uniform_buffer,
            0,
            bytemuck::cast_slice(&[GridUniform {
                inv_view_proj: inv_view_proj.into(),
                light_view_proj: light.into(),
                view_proj: view_proj.into(),
                camera_eye: [eye.x, eye.y, eye.z, 1.0],
                grid_color: parse_hex_color(&s.grid_color),
                void_color: void,
                axis_color: parse_hex_color(&s.axis_color),
                plumb: [0.0; 4],
                grid_extent: GRID_EXTENT,
                grid_level: 0.0,
                grid_spacing: s.grid_spacing.max(0.005),
                fog_density: s.fog_density,
                enable_shadows: if shadows { 1.0 } else { 0.0 },
                // The flat page has no floor: it fades in as the reveal plays.
                opacity: if scene.grid { (1.0 - aether) * (scene.reveal() * 1.8).min(1.0) * (1.0 - world_mix) } else { 0.0 },
                _pad: [0.0; 2],
            }]),
        );
        if let Some(frame) = &world {
            let uniform = TidewaterUniform::new(inv_view_proj.into(), pose.eye, frame);
            self.queue.write_buffer(&self.tidewater.uniform_buffer, 0, bytemuck::cast_slice(&[uniform]));
        }
        let field_alpha = if scene.particles { aether * (1.0 - world_mix) } else { 0.0 };
        if field_alpha > 0.0 {
            // The field travels with the camera, a little ahead of it.
            let field_centre = Vector3::new(eye.x, a.field_height * 0.45, eye.z - 0.4);
            let (right, up) = camera_axes(pose.forward());
            let local_eye = eye - field_centre;
            let color = parse_hex_color(&a.particle_color);
            self.queue.write_buffer(
                &self.particles.uniform_buffer,
                0,
                bytemuck::cast_slice(&[ParticleUniform {
                    view_proj: (view_proj * Matrix4::from_translation(field_centre)).into(),
                    camera_right: [right.x, right.y, right.z, 0.0],
                    camera_up: [up.x, up.y, up.z, 0.0],
                    camera_eye: [local_eye.x, local_eye.y, local_eye.z, 1.0],
                    bg_color: void,
                    color: [color[0], color[1], color[2], a.particle_opacity],
                    size: a.particle_size * PARTICLE_SCALE,
                    fog_density: a.fog_density,
                    field_alpha,
                    reach: 0.0,
                }]),
            );
        }

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        {
            // Always cleared, so a floor that stops casting loses its last shadows.
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_map.view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            if !casting.is_empty() {
                pass.set_pipeline(&self.shadow.pipeline);
                pass.set_bind_group(0, &self.shadow.light_bind_group, &[]);
                self.quads.bind(&mut pass);
                for &i in &casting {
                    self.quads.draw(&mut pass, 1, &self.casters[i].bind_group);
                }
            }
        }
        {
            let mut pass = gpu::begin_pass(&mut encoder, "world", view, &self.depth, void);
            if field_alpha > 0.0 {
                pass.set_pipeline(&self.particles.pipeline);
                pass.set_bind_group(0, &self.particles.uniform_bind_group, &[]);
                pass.set_vertex_buffer(0, self.particle_instances.slice(..));
                pass.draw(0..6, 0..self.particle_count);
            }
            if scene.grid && aether < 1.0 && world_mix < 1.0 {
                pass.set_pipeline(&self.grid.pipeline);
                pass.set_bind_group(0, &self.grid.uniform_bind_group, &[]);
                pass.set_bind_group(1, &self.grid.shadow_bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            if world.is_some() {
                pass.set_pipeline(&self.tidewater.pipeline);
                pass.set_bind_group(0, &self.tidewater.bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        self.queue.submit(std::iter::once(encoder.finish()));
    }
}

fn camera_axes(forward: Vector3<f32>) -> (Vector3<f32>, Vector3<f32>) {
    let right = forward.cross(Vector3::unit_y()).normalize();
    (right, right.cross(forward))
}
