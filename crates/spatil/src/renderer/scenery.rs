//! What is around the windows, drawn: constellations, villages' names and the place one would land on.

use cgmath::{EuclideanSpace, InnerSpace, Matrix4, Quaternion, Rad, Rotation3, Vector3};
use spatil_hud::render::quad::QuadUniform;
use spatil_hud::render::texture::TexturedQuad;
use spatil_services::tray::TrayPixmap;
use spatil_world::camera::Camera;
use spatil_world::scenery::{Block, Part, Sign, Spot};
use spatil_world::trip::wrap;

use crate::input::name_handle::Typing;
use crate::input::raycast::{Ray, plane_point};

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

/// Between a name and its "...", in heights of the name.
const DOTS_GAP: f32 = 0.35;
/// A fainter name can't be pointed at.
const SEEN: f32 = 0.12;
/// How far above and below its letters a name can be caught, in heights.
const REACH: f32 = 0.2;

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
    /// Pointed at: as bright as it gets, with "..." beside it.
    pub glow: f32,
    pub typing: Option<Typing>,
}

struct Name {
    quad: TexturedQuad,
    dots: Option<TexturedQuad>,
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
    pub fn set_names(&mut self, names: Vec<Written>, label: impl Fn(&str, Option<&Typing>) -> TrayPixmap) {
        let mut kept = std::mem::take(&mut self.scenery.names);
        for now in names {
            let same = |n: &Name| (n.now.sign.village, n.now.sign.spot) == (now.sign.village, now.sign.spot) && n.now.text == now.text && n.now.typing == now.typing;
            let mut name = match kept.iter().position(same) {
                Some(index) => Name { now, ..kept.swap_remove(index) },
                None => {
                    let quad = self.lettering(&label(&now.text, now.typing.as_ref()));
                    Name { quad, dots: None, now }
                }
            };
            if name.now.glow > 0.0 && name.dots.is_none() {
                name.dots = Some(self.lettering(&label("...", None)));
            }
            self.scenery.names.push(name);
        }
    }

    /// They are drawn again with the next frame.
    pub fn forget_names(&mut self) {
        self.scenery.names.clear();
    }

    fn lettering(&self, label: &TrayPixmap) -> TexturedQuad {
        self.hud.quads.texture(&self.device, &self.queue, label.width, label.height, label.width * 4, &label.bgra, true)
    }

    /// `blocks` each with how bright it is, `lit` with how much of it shows over the finished world.
    pub fn set_scenery(&mut self, blocks: impl Iterator<Item = (Block, f32)>, lit: impl Iterator<Item = (Block, f32)>) {
        let drawn = [blocks.map(|(b, bright)| self.instance(&b, bright, 1.0)).collect(), lit.map(|(b, shown)| self.instance(&b, 1.0, shown)).collect()];
        let bytes = |all: &[Vec<SolidInstance>; 2]| all.each_ref().map(|some| bytemuck::cast_slice::<_, u8>(some).to_vec());
        if bytes(&drawn) != bytes(&self.scenery.drawn) {
            self.scenery.solid.set(&self.device, &self.queue, &drawn[0], &drawn[1]);
            self.scenery.drawn = drawn;
        }
    }

    fn instance(&self, block: &Block, bright: f32, shown: f32) -> SolidInstance {
        let (star, space) = (self.aether.particle_color, self.aether.void_color);
        let (color, look) = match block.part {
            Part::Star => (lerp4(space, star, (0.75 * bright).min(1.0)), [0.6, 1.0]),
            Part::Line => (lerp4(space, star, (0.22 * bright).min(1.0)), [0.6, 0.0]),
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
        let dimmed = 1.0 - self.interaction.choice_dim * self.choice_dim;
        let chosen = self.choice.as_ref().and_then(|(choice, _)| choice.village);
        for (index, name) in self.scenery.names.iter().enumerate().filter(|(_, n)| n.now.shown > 0.0) {
            let now = &name.now;
            let distance = (now.sign.at - view.eye.to_vec()).magnitude();
            let (model, alpha) = self.name_model(name, view.eye.to_vec(), camera, density);
            let alpha = alpha + (1.0 - alpha) * now.bright.max(now.glow).max(now.typing.is_some() as u8 as f32);
            // Only as wide as it is written, from its first letter.
            let written = Matrix4::from_translation(Vector3::unit_x() * (now.written - 1.0) / 2.0)
                * Matrix4::from_nonuniform_scale(now.written.max(1e-3), 1.0, 1.0);
            // The one you're choosing has its name below it instead.
            let dimmed = if chosen == Some(now.sign.village) { 1.0 - self.choice_dim } else { dimmed };
            let mut uniform = QuadUniform::flat(view.view_proj * model * written, &name.quad, alpha * now.shown * dimmed);
            uniform.uv_scale[0] *= now.written;
            self.queue.write_buffer(&name.quad.uniform_buffer, 0, bytemuck::cast_slice(&[uniform]));
            if let Some(dots) = &name.dots {
                let [from, to] = beside(name, dots);
                let place = Matrix4::from_translation(Vector3::unit_x() * (from + to) / 2.0) * Matrix4::from_nonuniform_scale(to - from, 1.0, 1.0);
                let uniform = QuadUniform::flat(view.view_proj * model * place, dots, now.glow * now.shown);
                self.queue.write_buffer(&dots.uniform_buffer, 0, bytemuck::cast_slice(&[uniform]));
            }
            order.push((index, distance));
        }
        order.sort_by(|a, b| b.1.total_cmp(&a.1));
        order.into_iter().map(|(index, _)| index).collect()
    }

    /// How bright a village's stars are, while you choose where to go.
    pub fn starlight(&self, village: u32) -> f32 {
        let chosen = self.choice.as_ref().and_then(|(choice, _)| choice.village);
        match chosen {
            None => 1.0,
            Some(chosen) if chosen == village => 1.0 + self.choice_dim,
            Some(_) => 1.0 - self.interaction.choice_dim * self.choice_dim,
        }
    }

    /// Where a name is drawn for this eye, and how strongly at rest.
    fn name_model(&self, name: &Name, eye: Vector3<f32>, camera: &Camera, density: f32) -> (Matrix4<f32>, f32) {
        let distance = (name.now.sign.at - eye).magnitude();
        let wide = name.quad.width as f32 / name.quad.height.max(1) as f32;
        match name.now.sign.spot {
            Spot::Above => (self.over_the_village(name.now.sign.at, distance, wide, camera), NAME_ALPHA),
            Spot::Doorstep(_) => (on_the_floor(&name.now.sign, wide, eye, self.larger), FLOOR_NAME_ALPHA * (-density * distance).exp()),
        }
    }

    /// The nearest name `ray` meets: whose it is, whether on the "..." beside it, and where. The
    /// "..." is only there while that name is pointed at.
    pub fn name_at(&self, ray: &Ray, camera: &Camera, pointed_at: Option<u32>) -> Option<(u32, bool, Vector3<f32>)> {
        let mut best: Option<(f32, (u32, bool, Vector3<f32>))> = None;
        for name in &self.scenery.names {
            let village = name.now.sign.village;
            let (model, alpha) = self.name_model(name, camera.eye.to_vec(), camera, self.strata.fog_density);
            if alpha * name.now.shown < SEEN {
                continue;
            }
            let Some((at, hit, _)) = plane_point(&model, ray, (1, 1)) else { continue };
            let (x, y) = (at.x as f32 - 0.5, at.y as f32 - 0.5);
            let dots = name.dots.as_ref().filter(|_| pointed_at == Some(village)).map(|dots| beside(name, dots));
            let right = dots.map_or(0.5, |[_, to]| to);
            if y.abs() > 0.5 + REACH || x < -0.5 || x > right {
                continue;
            }
            let distance = (hit - ray.origin).magnitude();
            if best.is_none_or(|(d, _)| distance < d) {
                best = Some((distance, (village, x > 0.5, hit)));
            }
        }
        best.map(|(_, hit)| hit)
    }

    /// The corners of each of a village's names that shows, as they lie for `camera`.
    pub fn name_corners(&self, village: u32, camera: &Camera) -> Vec<Vector3<f32>> {
        let names = self.scenery.names.iter().filter(|n| n.now.sign.village == village && n.now.shown >= SEEN);
        let models = names.map(|name| self.name_model(name, camera.eye.to_vec(), camera, self.strata.fog_density).0);
        let corners = [[-0.5, -0.5], [0.5, -0.5], [-0.5, 0.5], [0.5, 0.5]];
        models.flat_map(|m| corners.map(|[x, y]| (m * cgmath::Vector4::new(x, y, 0.0, 1.0)).truncate())).collect()
    }

    /// The middle of each of a village's names that shows, from -1 to 1 across and up the monitor.
    pub fn name_middles(&self, village: u32, camera: &Camera) -> Vec<[f32; 2]> {
        let view_proj = camera.build_view_projection_matrix();
        let names = self.scenery.names.iter().filter(|n| n.now.sign.village == village);
        names
            .filter_map(|name| {
                let (model, alpha) = self.name_model(name, camera.eye.to_vec(), camera, self.strata.fog_density);
                let at = view_proj * model.w;
                (alpha * name.now.shown >= SEEN && at.w > 0.0).then(|| [at.x / at.w, at.y / at.w])
            })
            .collect()
    }

    /// Facing you, and as large on the monitor from anywhere.
    fn over_the_village(&self, at: Vector3<f32>, distance: f32, wide: f32, camera: &Camera) -> Matrix4<f32> {
        let height = NAME_PX * self.larger / crate::scene::WORLD_SCALE * distance.max(NAME_NEAR) / self.working_distance();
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
            let name = &self.scenery.names[index];
            self.hud.quads.draw(pass, 0, &name.quad.bind_group);
            if let Some(dots) = name.dots.as_ref().filter(|_| name.now.glow > 0.0) {
                self.hud.quads.draw(pass, 0, &dots.bind_group);
            }
        }
    }
}

/// Where the "..." starts and ends beside a name, in widths of the name from its middle.
fn beside(name: &Name, dots: &TexturedQuad) -> [f32; 2] {
    let width = |quad: &TexturedQuad| quad.width as f32 / quad.height.max(1) as f32;
    let wide = width(&name.quad).max(1e-3);
    let from = 0.5 + DOTS_GAP / wide;
    [from, from + width(dots) / wide]
}

fn on_the_floor(sign: &Sign, wide: f32, eye: Vector3<f32>, larger: f32) -> Matrix4<f32> {
    let away = eye - sign.at;
    let off = wrap(away.x.atan2(away.z) - sign.heading).clamp(-FLOOR_NAME_TURNS, FLOOR_NAME_TURNS);
    let turned = Quaternion::from_angle_y(Rad(sign.heading + off));
    let grown = (away.x.hypot(away.z) / FLOOR_NAME_NEAR).clamp(1.0, FLOOR_NAME_GROWS) * larger;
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
