//! What is around the windows, drawn: constellations, villages' names and the place one would land on.

use cgmath::{EuclideanSpace, InnerSpace, Matrix4, Quaternion, Rad, Rotation3, Vector3};
use spatil_hud::render::quad::QuadUniform;
use spatil_hud::render::texture::TexturedQuad;
use spatil_services::tray::TrayPixmap;
use spatil_world::camera::Camera;
use spatil_world::scenery::{Block, Part, Sign, Spot};
use spatil_world::trip::wrap;

use super::WgpuState;
use super::frame::{View, lerp4};
use super::solid::{SolidInstance, SolidPipeline, SolidUniform};

/// How tall the name over a village is on a monitor, in pixels, from past `NAME_NEAR`.
const NAME_PX: f32 = 30.0;
/// Nearer than this many units it grows no smaller in the world, so it looks larger.
const NAME_NEAR: f32 = 4.0;
const NAME_ALPHA: f32 = 0.7;
/// A name on the floor: as wide as if it were this tall, and stretched away from you like a road
/// marking, so that it reads from where you stand.
const FLOOR_NAME: f32 = 0.13;
const FLOOR_NAME_DEEP: f32 = 0.5;
const FLOOR_NAME_ALPHA: f32 = 0.5;
/// Farther than this it grows, to at most `FLOOR_NAME_GROWS` times.
const FLOOR_NAME_NEAR: f32 = 2.2;
const FLOOR_NAME_GROWS: f32 = 2.0;
/// How far it turns to face you, in radians.
const FLOOR_NAME_TURNS: f32 = 1.2;
/// Above the floor, so that they don't fight.
const FLOOR_NAME_LIFT: f32 = 0.002;

/// The place a window would land on.
const PANE_ALPHA: f32 = 0.006;
const EDGE_ALPHA: f32 = 0.35;

/// A name to draw: how much of it shows, how much is written yet, and how far it is towards its
/// brightest.
pub struct Written {
    pub sign: Sign,
    pub text: String,
    pub shown: f32,
    pub written: f32,
    pub bright: f32,
}

struct Name {
    quad: TexturedQuad,
    now: Written,
}

pub struct Scenery {
    pub(super) solid: SolidPipeline,
    drawn: [Vec<SolidInstance>; 2],
    names: Vec<Name>,
}

impl Scenery {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Self { solid: SolidPipeline::new(device, format), drawn: Default::default(), names: Vec::new() }
    }
}

impl WgpuState {
    /// The names to draw from now on; `label` draws the text of one that is new.
    pub fn set_names(&mut self, names: Vec<Written>, label: impl Fn(&str) -> TrayPixmap) {
        let mut kept = std::mem::take(&mut self.scenery.names);
        for now in names {
            let same = |n: &Name| (n.now.sign.village, n.now.sign.spot) == (now.sign.village, now.sign.spot) && n.now.text == now.text;
            let name = match kept.iter().position(same) {
                Some(index) => Name { now, ..kept.swap_remove(index) },
                None => {
                    let label = label(&now.text);
                    let (width, height) = (label.width, label.height);
                    let quad = self.hud.quads.texture(&self.device, &self.queue, width, height, width * 4, &label.bgra, true);
                    Name { quad, now }
                }
            };
            self.scenery.names.push(name);
        }
    }

    /// `lit` is drawn over the finished world, each with how much of it shows.
    pub fn set_scenery(&mut self, blocks: impl Iterator<Item = Block>, lit: impl Iterator<Item = (Block, f32)>) {
        let drawn = [blocks.map(|b| self.instance(&b, 1.0)).collect(), lit.map(|(b, shown)| self.instance(&b, shown)).collect()];
        let bytes = |all: &[Vec<SolidInstance>; 2]| all.each_ref().map(|some| bytemuck::cast_slice::<_, u8>(some).to_vec());
        if bytes(&drawn) != bytes(&self.scenery.drawn) {
            self.scenery.solid.set(&self.device, &self.queue, &drawn[0], &drawn[1]);
            self.scenery.drawn = drawn;
        }
    }

    fn instance(&self, block: &Block, shown: f32) -> SolidInstance {
        let (star, space) = (self.aether.particle_color, self.aether.void_color);
        let (color, look) = match block.part {
            Part::Star => (lerp4(space, star, 0.75), [0.6, 1.0]),
            Part::Line => (lerp4(space, star, 0.22), [0.6, 0.0]),
            Part::Pane | Part::Edge => (self.orb.accent_color, [1.0, 0.0]),
        };
        let alpha = match block.part {
            Part::Pane => PANE_ALPHA,
            Part::Edge => EDGE_ALPHA,
            Part::Star | Part::Line => 1.0,
        };
        SolidInstance {
            centre: block.centre.into(),
            axes: block.axes.map(Into::into),
            color: [color[0], color[1], color[2], alpha * shown],
            look,
        }
    }

    /// Writes this view's uniforms; returns the names to draw, farthest first.
    pub(super) fn prepare_scenery(&self, view: &View, camera: &Camera, presence: f32) -> Vec<usize> {
        let fog = lerp4(self.strata.void_color, self.aether.void_color, presence);
        let density = self.strata.fog_density + (self.aether.fog_density - self.strata.fog_density) * presence;
        self.scenery.solid.prepare(
            &self.queue,
            SolidUniform {
                view_proj: view.view_proj.into(),
                eye: [view.eye.x, view.eye.y, view.eye.z, 1.0],
                fog: [fog[0], fog[1], fog[2], density],
            },
        );
        let mut order: Vec<(usize, f32)> = Vec::new();
        for (index, name) in self.scenery.names.iter().enumerate().filter(|(_, n)| n.now.shown > 0.0) {
            let now = &name.now;
            let distance = (now.sign.at - view.eye.to_vec()).magnitude();
            let wide = name.quad.width as f32 / name.quad.height.max(1) as f32;
            let (model, alpha) = match now.sign.spot {
                Spot::Above => (self.over_the_village(now.sign.at, distance, wide, camera), NAME_ALPHA),
                Spot::Doorstep(_) => (on_the_floor(&now.sign, wide, view.eye.to_vec()), FLOOR_NAME_ALPHA * (-density * distance).exp()),
            };
            let alpha = alpha + (1.0 - alpha) * now.bright;
            // Only as wide as it is written, from its first letter.
            let written = Matrix4::from_translation(Vector3::unit_x() * (now.written - 1.0) / 2.0)
                * Matrix4::from_nonuniform_scale(now.written.max(1e-3), 1.0, 1.0);
            let mut uniform = QuadUniform::flat(view.view_proj * model * written, &name.quad, alpha * now.shown);
            uniform.uv_scale[0] *= now.written;
            self.queue.write_buffer(&name.quad.uniform_buffer, 0, bytemuck::cast_slice(&[uniform]));
            order.push((index, distance));
        }
        order.sort_by(|a, b| b.1.total_cmp(&a.1));
        order.into_iter().map(|(index, _)| index).collect()
    }

    /// Facing you, and as large on the monitor from anywhere.
    fn over_the_village(&self, at: Vector3<f32>, distance: f32, wide: f32, camera: &Camera) -> Matrix4<f32> {
        let height = NAME_PX / crate::scene::WORLD_SCALE * distance.max(NAME_NEAR) / self.working_distance();
        let right = camera.forward().cross(camera.up).normalize();
        let up = right.cross(camera.forward());
        Matrix4::from_cols(
            (right * height * wide).extend(0.0),
            (up * height).extend(0.0),
            (-camera.forward()).extend(0.0),
            (at + Vector3::unit_y() * height / 2.0).extend(1.0),
        )
    }

    pub(super) fn draw_names(&self, pass: &mut wgpu::RenderPass<'_>, names: &[usize]) {
        if names.is_empty() {
            return;
        }
        pass.set_pipeline(&self.quad_pipeline.fading);
        self.hud.quads.bind(pass);
        for &index in names {
            self.hud.quads.draw(pass, 0, &self.scenery.names[index].quad.bind_group);
        }
    }
}

fn on_the_floor(sign: &Sign, wide: f32, eye: Vector3<f32>) -> Matrix4<f32> {
    let away = eye - sign.at;
    let off = wrap(away.x.atan2(away.z) - sign.heading).clamp(-FLOOR_NAME_TURNS, FLOOR_NAME_TURNS);
    let turned = Quaternion::from_angle_y(Rad(sign.heading + off));
    let grown = (away.x.hypot(away.z) / FLOOR_NAME_NEAR).clamp(1.0, FLOOR_NAME_GROWS);
    let front = Quaternion::from_angle_y(Rad(sign.heading)) * Vector3::unit_z();
    // It grows towards you, never under the windows.
    let centre = sign.at + front * FLOOR_NAME_DEEP * (grown - 1.0) / 2.0;
    Matrix4::from_cols(
        (turned * Vector3::unit_x() * FLOOR_NAME * wide * grown).extend(0.0),
        (turned * -Vector3::unit_z() * FLOOR_NAME_DEEP * grown).extend(0.0),
        Vector3::unit_y().extend(0.0),
        (centre + Vector3::unit_y() * FLOOR_NAME_LIFT).extend(1.0),
    )
}
