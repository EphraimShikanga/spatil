use std::collections::{HashMap, HashSet};

use cgmath::{EuclideanSpace, InnerSpace, Matrix4, SquareMatrix, Vector3, Vector4};
use spatil_hud::render::gpu::{begin_pass, begin_pass_over};
use spatil_hud::render::quad::{QuadUniform, hud_mvp, projected_mvp};
use spatil_hud::render::texture::TexturedQuad;
use spatil_world::camera::Camera;
use spatil_world::landing::{Screen, Window};

use super::WgpuState;
use smithay::reexports::wayland_server::backend::ObjectId;
use super::LockView;
use super::backdrop::BackdropUniform;
use super::cursor::CursorSource;
use super::grid::GridUniform;
use super::night_light::NightLightUniform;
use super::particles::ParticleUniform;
use super::rotate::piece_matrix;
use super::pipeline;
use super::shadow::LightUniform;
use crate::scene::components::{Leaving, ModalDim, OnGlass, Opening, Popup, Presentation, Tethered, Transform, WaylandSurface, WindowState};
use crate::scene::systems::{POPUP_LIFT, update_world_matrices};
use crate::state::window_back::LABEL_SCALE;

const POPUP_SORT_EPSILON: f32 = 1e-3;
/// A dialog sorts this far in front of its parent: past any stack of the parent's menus.
const DIALOG_SORT_STEP: f32 = 64.0 * POPUP_SORT_EPSILON;
/// How far a window's colour goes toward the dim colour behind its modal dialog.
const MODAL_PARENT_DIM: f32 = 0.35;
/// Parent chains are cut here; smithay refuses loops, this is a backstop.
const MAX_DIALOG_CHAIN: u32 = 16;

/// The back of a window next to the shell's body colour, as its card is.
const BACK_LIFT: f32 = 1.3;
/// The share of a window's back its label may take.
pub(crate) const LABEL_ROOM: f32 = 0.7;

/// What the last frame drew, for the session-lock report.
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct FrameDraw {
    pub locked: bool,
    pub solid: bool,
    pub lock_surfaces: usize,
    pub windows: usize,
    pub hud_layers: usize,
    pub tray: usize,
    pub panels: usize,
    pub text_glyphs: usize,
    pub orb: bool,
    pub cursor: bool,
    pub night_light: bool,
    /// The screen is off: a black frame.
    pub off: bool,
    /// Nothing but a fullscreen window.
    pub bare: bool,
    /// Nothing was drawn: the screen has the app's own picture.
    pub straight: bool,
    /// The card that asks for a password, which no picture of the screen has.
    pub private: bool,
}

/// Further than anything on the glass is from anything else on it.
const LEAVING_SORT_STEP: f32 = 100.0;
/// The least width of the lit edge, in pixels of the screen: of the window you're choosing, and of
/// the one with the keyboard.
const CHOSEN_EDGE: f32 = 5.0;
const LIT_EDGE: f32 = 2.0;
/// The idle dim's darkening at full weight: the design's rgba(0,0,0,0.55) over everything.
pub const IDLE_DIM: f32 = 0.55;

/// The glass tint, then the dim over it, as one tint (the shader mixes once).
fn dim_tint(tint: [f32; 4], dim: [f32; 3], amount: f32) -> [f32; 4] {
    let a = tint[3];
    let total = a + amount - a * amount;
    if total <= 1e-6 {
        return tint;
    }
    let mix = |g: f32, d: f32| (g * a * (1.0 - amount) + d * amount) / total;
    [mix(tint[0], dim[0]), mix(tint[1], dim[1]), mix(tint[2], dim[2]), total]
}

fn faded([r, g, b, a]: [f32; 4], solidity: f32) -> [f32; 4] {
    [r, g, b, a * solidity]
}

pub(super) fn lerp4(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

/// The frustum covers every screen's worth of floor at `WORLD_SCALE` plus a margin, around a
/// point a little ahead of the eye.
fn light_view_projection(light_position: [f32; 3], screen: (u32, u32), camera: &Camera, floor: f32, texels: u32) -> Matrix4<f32> {
    let radius = screen.0.max(screen.1) as f32 / crate::scene::WORLD_SCALE / 2.0 + 3.0;
    let forward = camera.forward();
    let ahead = Vector3::new(forward.x, 0.0, forward.z) * radius * 0.5;
    let centre = Vector3::new(camera.eye.x, floor, camera.eye.z) + ahead;
    let mut light = pipeline::light_view_projection(light_position, radius) * Matrix4::from_translation(-centre);
    // The world's origin stays on a whole texel, so the shadows' edges don't crawl as you move.
    let half = texels.max(1) as f32 / 2.0;
    let snap = |v: f32| (v * half).round() / half;
    (light.w.x, light.w.y) = (snap(light.w.x), snap(light.w.y));
    light
}

/// The matrices a frame's passes share.
pub(super) struct View {
    pub(super) view_proj: Matrix4<f32>,
    inv_view_proj: Matrix4<f32>,
    light_view_proj: Matrix4<f32>,
    pub(super) eye: cgmath::Point3<f32>,
    forward: Vector3<f32>,
}

impl View {
    /// Grows towards the viewer: what is behind sorts first.
    fn nearness(&self, model: &Matrix4<f32>) -> f32 {
        (self.eye.to_vec() - model.w.truncate()).dot(self.forward)
    }
}

/// A window's quad, or the label on its back.
#[derive(Clone, Copy)]
enum Drawn {
    /// An index into `quads`.
    Surface(usize),
    /// An index into `backs`.
    Label(usize),
    /// The name of the window you're choosing.
    Name,
    /// Where a window is about to be, an index into `waiting`: the panel, and what it says.
    Plate(usize),
    Waiting(usize),
    /// What is said on a window whose app doesn't answer, an index into `frozen_lines`.
    Frozen(usize),
}

/// Visible surfaces with their sort keys, back to front.
#[derive(Default)]
struct Windows {
    /// In the world.
    ambient: Vec<(Drawn, f32)>,
    /// In the world, and near enough to see through.
    fading: Vec<(Drawn, f32)>,
    /// In the world, and lit while the rest of it is dark.
    lit: Vec<(Drawn, f32)>,
    /// Over it: in a tile, or fullscreen.
    raised: Vec<(Drawn, f32)>,
    /// Over all of those.
    spotlit: Vec<(Drawn, f32)>,
    /// The name of the one you're choosing.
    names: Vec<(Drawn, f32)>,
}

/// What a window over the world is there as.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Raised {
    Tiled,
    Fullscreen,
    Spotlit,
    /// On the glass of an output with a view of its own.
    Elsewhere,
}

/// Where on a window a label goes.
#[derive(Clone, Copy)]
enum Side {
    Front,
    Back,
    /// Its front, on the glass: the screen's pixels to one of the window's, to keep to whole ones.
    Glass(Option<f32>),
}

/// How a window in the world looks from the eye.
struct Look {
    window: Window,
    solidity: f32,
    behind: bool,
}

/// One output's frame: where it goes, which camera sees it, and what it shows.
pub struct RenderTarget<'a> {
    /// The output's name.
    pub name: &'a str,
    pub view: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    /// In pixels.
    pub size: (u32, u32),
    /// Pixels per logical unit.
    pub scale: f64,
    /// The output's place in the layout: the cursor's corners are global.
    pub origin: (f32, f32),
    pub camera: &'a Camera,
    /// What `camera` sees it through.
    pub screen: Screen,
    /// Nothing over the world on other outputs is in sight from here.
    pub own_view: bool,
    /// How much of the world a fade covers, 0 to 1.
    pub veil: f32,
    /// Layer surfaces, the orb and its panels.
    pub hud: bool,
    /// The cursor quad.
    pub cursor: bool,
    /// Drawn for the screen itself: with the cursor and night light.
    pub finished: bool,
    /// Only what stands in the world: nothing on the glass, and nothing over it.
    pub world_only: bool,
    /// The screen is off: black.
    pub off: bool,
    /// The session is locked: only this output's lock surface.
    pub lock: Option<&'a LockView>,
}

impl RenderTarget<'_> {
    /// Its size in logical units: what layer rects and the cursor are placed in.
    pub fn logical(&self) -> (f32, f32) {
        let k = self.scale.max(0.1);
        ((self.size.0.max(1) as f64 / k) as f32, (self.size.1.max(1) as f64 / k) as f32)
    }
}

impl WgpuState {
    /// Poses the eye for this frame and every window's world matrix, once for all outputs.
    pub fn pose_world(&mut self, world: &mut hecs::World) {
        self.pose_camera();
        update_world_matrices(world);
    }

    /// Draws one output's frame into `target.view` (a winit swapchain image or a DRM scanout
    /// texture) and submits it. The backend owns acquire/present; this never touches a `Surface`.
    pub fn render(&mut self, world: &hecs::World, target: &RenderTarget) -> FrameDraw {
        if target.off {
            return self.render_off(target);
        }
        if let Some(lock) = target.lock {
            return self.render_locked(lock, target);
        }
        if let Some((_, picture)) = self.frozen.clone().filter(|(name, _)| name == target.name) {
            return self.render_frozen(&picture, target);
        }
        let night_light = target.finished && self.prepare_night_light();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Render Encoder"),
            });

        let presence = self.scene_presence();
        let camera = target.camera;

        // A fullscreen window is the whole picture: the world behind is not dimmed,
        // it is not drawn.
        // Only on its own output: the others keep showing the world.
        let (raised, world_hidden) = {
            let mut world_hidden = false;
            let mut raised: HashMap<hecs::Entity, Raised> = HashMap::new();
            for (entity, (presentation, on, surface, opening)) in world.query::<(Option<&Presentation>, Option<&OnGlass>, &WaylandSurface, Option<&Opening>)>().iter().filter(|_| !target.world_only) {
                let Some(output) = presentation.map(|p| &p.output).or(on.map(|on| &on.output)).filter(|_| surface.visible) else { continue };
                let state = match presentation.map(|p| p.state) {
                    _ if target.own_view && output != target.name => Raised::Elsewhere,
                    Some(WindowState::Fullscreen) => Raised::Fullscreen,
                    Some(WindowState::Spotlit) => Raised::Spotlit,
                    None => Raised::Tiled,
                };
                let grows = opening.is_some_and(|opening| opening.0.grows());
                world_hidden |= state == Raised::Fullscreen && output == target.name && !grows;
                raised.insert(entity, state);
            }
            for (entity, leaving) in world.query::<&Leaving>().iter().filter(|_| !target.world_only) {
                let state = match leaving.solid {
                    _ if target.own_view && leaving.output != target.name => Raised::Elsewhere,
                    true => Raised::Fullscreen,
                    false => Raised::Tiled,
                };
                raised.insert(entity, state);
            }
            (raised, world_hidden)
        };
        let field_alpha = if world_hidden { 0.0 } else { presence };
        let grid_alpha = if world_hidden { 0.0 } else { 1.0 - presence };
        let flat = self.flat_backdrop.is_some();
        let draw_particles = field_alpha > 0.001 && !flat;
        let draw_grid = grid_alpha > 0.001 && !flat;
        let draw_scenery = !world_hidden && !flat;
        let dim = self.backdrop_dim.get(target.name).copied().unwrap_or(0.0) * self.interaction.backdrop_dim_color[3];
        let draw_backdrop = dim > 0.001 && !world_hidden && !target.world_only;
        let clear = self
            .flat_backdrop
            .unwrap_or_else(|| lerp4(self.strata.void_color, self.aether.void_color, presence));
        let matrices = View {
            view_proj: camera.build_view_projection_matrix(),
            inv_view_proj: camera
                .build_inverse_view_projection_matrix()
                .unwrap_or_else(Matrix4::identity),
            light_view_proj: light_view_projection(
                self.strata.light_position,
                self.world_extent,
                camera,
                self.strata.grid_level,
                self.shadow_map.size,
            ),
            eye: camera.eye,
            forward: camera.forward(),
        };

        let windows = self.prepare_windows(world, &matrices, target, &raised, world_hidden, presence);
        let layers = if target.world_only { Vec::new() } else { self.prepare_layers(target) };
        if target.hud {
            self.prepare_orb(target.size);
            self.prepare_hud();
        }
        let icon_flies = !target.world_only && self.prepare_flying_icon(target);
        let cursor_drawn = target.finished && target.cursor && self.prepare_cursor(target);

        let names = if draw_scenery { self.prepare_scenery(&matrices, camera, presence) } else { Vec::new() };

        // Runs even with no windows, so the map is cleared to 1.0 (unoccluded)
        // every frame rather than sampled stale by the grid.
        if draw_grid && self.strata.enable_shadows {
            self.draw_shadows(&mut encoder, &matrices, &windows);
        }
        if draw_grid {
            self.prepare_grid(&matrices, grid_alpha);
        }
        if draw_backdrop {
            self.prepare_backdrop(dim);
        }
        if draw_particles {
            self.prepare_particles(&matrices, camera, field_alpha);
        }
        let veil = target.veil.clamp(0.0, 1.0);
        if veil > 0.001 {
            self.queue.write_buffer(
                &self.veil.uniform_buffer,
                0,
                bytemuck::cast_slice(&[BackdropUniform { color: [clear[0], clear[1], clear[2], veil] }]),
            );
        }
        let farewell = if target.world_only { 0.0 } else { self.farewell.dim };
        if farewell > 0.001 {
            self.queue.write_buffer(
                &self.farewell_backdrop.uniform_buffer,
                0,
                bytemuck::cast_slice(&[BackdropUniform { color: [0.0, 0.0, 0.0, farewell] }]),
            );
        }
        let idle_dim = if target.world_only { 0.0 } else { self.dimmed(target.name) };
        if idle_dim > 0.001 {
            self.queue.write_buffer(
                &self.idle_backdrop.uniform_buffer,
                0,
                bytemuck::cast_slice(&[BackdropUniform { color: [0.0, 0.0, 0.0, idle_dim] }]),
            );
        }

        {
            let mut pass = begin_pass(&mut encoder, "Render Pass", target.view, target.depth, clear);
            // Backdrop first, windows, then the floor last (fills where no window drew).
            if draw_particles {
                self.draw_particles(&mut pass);
            }
            // Before the windows: Aether's are glass.
            if draw_scenery {
                self.scenery.solid.draw(&mut pass);
            }
            self.draw_windows(&mut pass, &self.quad_pipeline.pipeline, &windows.ambient);
            if draw_grid {
                self.draw_grid(&mut pass);
            }
            if draw_scenery {
                self.scenery.solid.draw_glowing(&mut pass);
            }
            self.draw_names(&mut pass, &names);
            self.draw_windows(&mut pass, &self.quad_pipeline.fading, &windows.fading);
            if veil > 0.001 {
                pass.set_pipeline(&self.veil.pipeline);
                pass.set_bind_group(0, &self.veil.uniform_bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            if farewell > 0.001 {
                pass.set_pipeline(&self.farewell_backdrop.pipeline);
                pass.set_bind_group(0, &self.farewell_backdrop.uniform_bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            self.draw_windows(&mut pass, &self.quad_pipeline.fading, &windows.lit);
            // Everything but an app's settings darkens.
            self.draw_windows(&mut pass, &self.quad_pipeline.over, &windows.raised);
            if draw_backdrop {
                self.draw_backdrop(&mut pass);
            }
            self.draw_windows(&mut pass, &self.quad_pipeline.over, &windows.spotlit);
            self.draw_windows(&mut pass, &self.quad_pipeline.over, &windows.names);
            self.draw_layers(&mut pass, &layers);
            // Idle: every window and layer darkens, even fullscreen; the orb and its strip stay
            // bright, and the shell shows nothing else while dimmed.
            if idle_dim > 0.001 {
                pass.set_pipeline(&self.idle_backdrop.pipeline);
                pass.set_bind_group(0, &self.idle_backdrop.uniform_bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            if target.hud {
                self.draw_orb(&mut pass);
                self.hud.draw(&mut pass);
            }
            if icon_flies {
                self.draw_flying_icon(&mut pass);
            }
            if cursor_drawn {
                self.draw_cursor(&mut pass, target.size);
            }
            self.draw_night_light(&mut pass, night_light, target.size);
        }

        self.submit_frame(encoder.finish());
        let hud = target.hud;
        let others = [&windows.ambient, &windows.fading, &windows.lit, &windows.spotlit, &windows.names];
        let shell = hud && (self.orb_frame.is_some() || !self.hud.is_empty());
        let bare = world_hidden && others.iter().all(|list| list.is_empty()) && layers.is_empty() && !shell && !icon_flies && !cursor_drawn;
        FrameDraw {
            bare: bare && idle_dim <= 0.001,
            windows: [&windows.ambient, &windows.fading, &windows.lit, &windows.raised, &windows.spotlit]
                .iter()
                .map(|list| list.iter().filter(|(drawn, _)| matches!(drawn, Drawn::Surface(_))).count())
                .sum(),
            hud_layers: layers.len(),
            tray: if hud { self.hud.icon_count() } else { 0 },
            panels: if hud { self.hud.panel_count() } else { 0 },
            text_glyphs: if hud { self.hud.glyph_count() } else { 0 },
            orb: hud && self.orb_frame.is_some(),
            cursor: cursor_drawn,
            night_light,
            ..FrameDraw::default()
        }
    }

    /// How dark everything but the orb is on output `name`: idle, behind the app drawer, or at the end.
    fn dimmed(&self, name: &str) -> f32 {
        let drawer = if self.drawer_dim.0 == name { self.drawer_dim.1 } else { 0.0 };
        1.0 - (1.0 - self.idle_dim.clamp(0.0, 1.0) * IDLE_DIM) * (1.0 - drawer) * (1.0 - self.farewell.dark)
    }

    /// What `render` would draw over a fullscreen window of output `name` besides other windows.
    /// `hud` and `cursor` as in its `RenderTarget`.
    pub(crate) fn drawn_besides_windows(&self, name: &str, hud: bool, cursor: bool) -> Option<&'static str> {
        let here = [
            (self.frozen.as_ref().is_some_and(|(on, _)| on == name), "the screen stands still to be captured"),
            (self.hud_layout.iter().any(|quad| quad.output == name), "a panel of another program"),
            (self.frozen_lines.iter().any(|line| line.on.as_deref() == Some(name) && line.shown > 0.0), "an app that doesn't answer"),
            (hud && self.orb_frame.is_some(), "the orb"),
            (hud && self.private.is_some(), "the question for a password"),
            (hud && !self.hud.is_empty(), "a panel or words of Spatil"),
            (self.flying_icon.as_ref().is_some_and(|icon| icon.output == name), "an icon on its way"),
            (cursor && self.cursor_quad().is_some(), "the pointer, which has no plane of its own"),
            (self.dimmed(name) > 0.001, "the screen is dimmed"),
            (self.farewell.dim > 0.001, "the computer is shutting down"),
            (self.choosing || self.choice.is_some(), "you are choosing a window"),
        ];
        here.into_iter().find_map(|(shows, what)| shows.then_some(what))
    }

    /// The same for the monitor itself, with what only you may see.
    pub(crate) fn render_for_you(&mut self, world: &hecs::World, target: &RenderTarget) -> FrameDraw {
        if !target.hud || target.lock.is_some() {
            return self.render(world, target);
        }
        let Some((contents, orb)) = self.private.take() else { return self.render(world, target) };
        let others = (self.hud.swap_contents(contents), self.orb_frame.replace(orb));
        let frame = self.render(world, target);
        let orb = std::mem::replace(&mut self.orb_frame, others.1);
        self.private = orb.map(|orb| (self.hud.swap_contents(others.0), orb));
        // Its counts would tell how many letters there are.
        FrameDraw { private: true, panels: 0, text_glyphs: 0, tray: 0, ..frame }
    }

    fn prepare_hud(&mut self) {
        self.hud.shape();
        (self.hud.accent, self.hud.body) = (self.orb.accent_color, self.orb.body_color);
        self.hud.upload();
    }

    /// A screen that stands still while you choose a piece of it: `picture`, and the HUD over it.
    fn render_frozen(&mut self, picture: &wgpu::Texture, target: &RenderTarget) -> FrameDraw {
        let (size, view) = ((picture.width(), picture.height()), picture.create_view(&wgpu::TextureViewDescriptor::default()));
        let whole = piece_matrix(smithay::utils::Transform::Normal, [0, 0, size.0, size.1], size);
        self.rotate_pipeline.copy(&self.device, &self.queue, &view, whole, target.view);
        if target.hud {
            self.prepare_hud();
        }
        let night_light = target.finished && self.prepare_night_light();
        let cursor = target.finished && target.cursor && self.prepare_cursor(target);
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frozen screen") });
        {
            let mut pass = begin_pass_over(&mut encoder, "frozen screen pass", target.view, target.depth);
            if target.hud {
                self.hud.draw(&mut pass);
            }
            if cursor {
                self.draw_cursor(&mut pass, target.size);
            }
            self.draw_night_light(&mut pass, night_light, target.size);
        }
        self.queue.submit([encoder.finish()]);
        let (panels, text_glyphs) = if target.hud { (self.hud.panel_count(), self.hud.glyph_count()) } else { (0, 0) };
        FrameDraw { panels, text_glyphs, cursor, night_light, ..FrameDraw::default() }
    }

    /// Sorts the visible surfaces and writes their uniforms.
    fn prepare_windows(
        &self,
        world: &hecs::World,
        view: &View,
        target: &RenderTarget,
        raised: &HashMap<hecs::Entity, Raised>,
        world_hidden: bool,
        presence: f32,
    ) -> Windows {
        let screen = &target.screen;
        let depth_key: HashMap<hecs::Entity, f32> = world
            .query::<&Transform>()
            .iter()
            .map(|(entity, transform)| (entity, view.nearness(&transform.world_matrix)))
            .collect();
        let window_alpha = 1.0 + (self.aether.glass_alpha - 1.0) * presence;
        let glass_tint = lerp4([0.0; 4], self.aether.glass_tint, presence);

        // Each quad writes its own uniform buffer so both the shadow and color
        // passes read final values without a mid-pass rewrite.
        // A dialog belongs to its window's family: raised with it, sorted just in front of it.
        let tethers: HashMap<hecs::Entity, hecs::Entity> =
            world.query::<&Tethered>().iter().map(|(entity, t)| (entity, t.parent)).collect();
        let family = |entity: hecs::Entity| {
            let (mut root, mut levels) = (entity, 0);
            while let Some(&parent) = tethers.get(&root) {
                root = parent;
                levels += 1;
                if levels >= MAX_DIALOG_CHAIN {
                    break;
                }
            }
            (root, levels)
        };
        let under = |root: hecs::Entity| world.get::<&Leaving>(root).map_or(0.0, |leaving| leaving.depth as f32 * LEAVING_SORT_STEP);
        let sort_key = |entity: hecs::Entity, own: f32| match family(entity) {
            (root, 0) => own - under(root),
            (root, levels) => depth_key.get(&root).copied().unwrap_or(own) + levels as f32 * DIALOG_SORT_STEP - under(root),
        };
        let dim_colour = self.interaction.backdrop_dim_color;
        let is_raised = |window: hecs::Entity| raised.contains_key(&family(window).0);
        let looks: HashMap<hecs::Entity, Look> = world
            .query::<(&Transform, &WaylandSurface)>()
            .without::<&Popup>()
            .iter()
            .filter(|(entity, (_, surface))| surface.visible && !is_raised(*entity))
            .map(|(entity, (transform, surface))| {
                let window = Window::drawn(&transform.world_matrix, surface.size.0);
                let eye = view.eye.to_vec();
                (entity, Look { window, solidity: window.solidity(eye, screen), behind: window.seen_from_behind(eye) })
            })
            .collect();
        let lit_by_choice = |id: &ObjectId| self.choice.as_ref().is_some_and(|(choice, _)| choice.lit.contains(id));
        let chosen_ones: HashSet<hecs::Entity> =
            world.query::<&WaylandSurface>().iter().filter(|(_, s)| lit_by_choice(&s.id)).map(|(entity, _)| family(entity).0).collect();
        let leaving = self.farewell.dim > 0.001 && !target.world_only;
        let stays: HashSet<hecs::Entity> = match leaving {
            true => world.query::<&WaylandSurface>().iter().filter(|(_, s)| self.farewell.lit.contains(&s.id)).map(|(entity, _)| family(entity).0).collect(),
            false => HashSet::new(),
        };
        let below_all = self.choice.as_ref().is_some_and(|(choice, _)| choice.below_all_on.is_some());
        let mut around: Vec<Matrix4<f32>> = Vec::new();
        let back_colour = [self.orb.body_color[0] * BACK_LIFT, self.orb.body_color[1] * BACK_LIFT, self.orb.body_color[2] * BACK_LIFT, 1.0];
        let mut windows = Windows::default();
        for (entity, (transform, wayland_surface, popup, modal_dim)) in world
            .query::<(
                &Transform,
                &WaylandSurface,
                Option<&Popup>,
                Option<&ModalDim>,
            )>()
            .iter()
        {
            if !wayland_surface.visible {
                continue;
            }
            let window = popup.map_or(entity, |popup| popup.root);
            let state = raised.get(&family(window).0).copied();
            if state == Some(Raised::Elsewhere) || world_hidden && matches!(state, None | Some(Raised::Tiled)) {
                continue;
            }
            let look = looks.get(&window);
            let behind = look.is_some_and(|l| l.behind);
            let solidity = look.map_or(1.0, |l| l.solidity);
            if behind && popup.is_some_and(Popup::is_menu) {
                continue;
            }
            // Aether's glass would let the clear colour bleed through the pane.
            // Nor is one that fills the screen seen through tinted glass: it has the app's colours.
            let (alpha, window_tint) = if state == Some(Raised::Fullscreen) { (1.0, [0.0; 4]) } else { (window_alpha, glass_tint) };
            if let Some(idx) = self
                .quads
                .iter()
                .position(|(qid, _)| *qid == wayland_surface.id)
            {
                let model = transform.world_matrix;
                let chosen = self.choosing && lit_by_choice(&wayland_surface.id);
                // One that fills the screen is plainly the one you're using.
                let lit = chosen || !self.choosing && state != Some(Raised::Fullscreen) && self.focused_surface.as_ref() == Some(&wayland_surface.id);
                // A pixel of the screen, as far away as the window is.
                let pixel = -view.nearness(&model) * screen.pixel;
                let least = if chosen { CHOSEN_EDGE } else { LIT_EDGE };
                let passed_over = self.choice.is_some() && !chosen_ones.contains(&family(window).0);
                let passed = if passed_over && state.is_none() { self.choice_dim } else { 0.0 };
                let frozen = self.frozen_lines.iter().position(|line| line.id == wayland_surface.id).filter(|_| !behind);
                let stays = stays.contains(&family(window).0);
                // What is over the world isn't behind the dark that lies on it.
                let left = if leaving && !stays && state.is_some() { self.farewell.dim } else { 0.0 };
                let dimmed = (frozen.map_or(0.0, |at| self.frozen_lines[at].shown).max(passed) * self.interaction.choice_dim).max(left);
                let quad = &self.quads[idx].1.quad;
                self.queue.write_buffer(
                    &quad.uniform_buffer,
                    0,
                    bytemuck::cast_slice(&[QuadUniform {
                        mvp: (view.view_proj * model).into(),
                        model: model.into(),
                        uv_scale: quad.uv().1,
                        alpha: alpha * transform.opacity * solidity,
                        border_width: if lit && self.interaction.focus_border_width > 0.0 {
                            self.interaction.focus_border_width.max(pixel * least)
                        } else {
                            0.0
                        },
                        tint: match modal_dim {
                            _ if behind => back_colour,
                            Some(dim) if dim.0 > 0.0 => dim_tint(
                                window_tint,
                                [dim_colour[0], dim_colour[1], dim_colour[2]],
                                (MODAL_PARENT_DIM * dim.0).max(dimmed),
                            ),
                            _ if dimmed > 0.0 => dim_tint(window_tint, [0.0; 3], dimmed),
                            _ => window_tint,
                        },
                        border_color: faded(self.interaction.focus_border_color, solidity),
                        surface_alpha: if quad.has_alpha { 1.0 } else { 0.0 },
                        _pad: 0.0,
                        uv_offset: quad.uv().0,
                    }]),
                );
                let key = match popup {
                    Some(popup) => {
                        let root = depth_key.get(&popup.root).copied().unwrap_or_else(|| view.nearness(&model));
                        sort_key(popup.root, root) + popup.layer() * POPUP_SORT_EPSILON
                    }
                    None => sort_key(entity, depth_key.get(&entity).copied().unwrap_or_else(|| view.nearness(&model))),
                };
                let list = match state {
                    Some(Raised::Spotlit) => &mut windows.spotlit,
                    Some(_) => &mut windows.raised,
                    None if stays => &mut windows.lit,
                    None if solidity < 1.0 => &mut windows.fading,
                    None => &mut windows.ambient,
                };
                list.push((Drawn::Surface(idx), key));
                if below_all && lit_by_choice(&wayland_surface.id) {
                    around.push(model);
                } else if chosen && let Some(name) = self.prepare_name(view, screen, &model, state.is_some()) {
                    windows.names.push((name, key));
                }
                // Over the window's own menus, and under its dialogs.
                if let Some(at) = frozen
                    && self.prepare_frozen(at, view, &model, wayland_surface.size, transform.opacity * solidity)
                {
                    list.push((Drawn::Frozen(at), key + DIALOG_SORT_STEP / 2.0));
                }
                if let Some(look) = look.filter(|l| l.behind && popup.is_none())
                    && let Some(label) = self.prepare_back_label(&wayland_surface.id, view, look, alpha * transform.opacity * solidity)
                {
                    list.push((label, key + POPUP_SORT_EPSILON));
                }
            }
        }
        if below_all && let Some(name) = self.prepare_name_below(view, target, &around) {
            windows.names.push((name, 0.0));
        }
        if !world_hidden {
            self.prepare_waiting(view, target, window_alpha, back_colour, &mut windows);
        }
        let back_to_front =
            |a: &(Drawn, f32), b: &(Drawn, f32)| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal);
        windows.ambient.sort_by(back_to_front);
        windows.fading.sort_by(back_to_front);
        windows.lit.sort_by(back_to_front);
        windows.raised.sort_by(back_to_front);
        windows.spotlit.sort_by(back_to_front);
        windows
    }

    /// The panels that stand for windows to come, each like the back of one.
    fn prepare_waiting(&self, view: &View, target: &RenderTarget, alpha: f32, colour: [f32; 4], windows: &mut Windows) {
        let eye = view.eye.to_vec();
        for (index, panel) in self.waiting.iter().enumerate().filter(|(_, panel)| panel.shown > 0.001) {
            if panel.raised.as_ref().is_some_and(|raised| target.world_only || target.own_view && raised.output != target.name) {
                continue;
            }
            let (model, window) = (panel.model(), &panel.window);
            let solidity = if panel.raised.is_some() { 1.0 } else { window.solidity(eye, &target.screen) };
            let alpha = alpha * panel.shown * solidity;
            let plate = &panel.plate.quad;
            let uniform = QuadUniform { model: model.into(), tint: colour, ..QuadUniform::flat(view.view_proj * model, plate, alpha) };
            self.queue.write_buffer(&plate.uniform_buffer, 0, bytemuck::cast_slice(&[uniform]));
            let key = view.nearness(&model) + panel.raised.as_ref().map_or(-2.0 * POPUP_SORT_EPSILON, |raised| raised.rank);
            let list = match &panel.raised {
                Some(_) => &mut windows.raised,
                None if alpha < 1.0 => &mut windows.fading,
                None => &mut windows.ambient,
            };
            list.push((Drawn::Plate(index), key));
            if let Some(label) = panel.picture().filter(|_| panel.words > 0.001) {
                let side = match panel.raised {
                    Some(_) => Side::Glass(panel.label.whole_pixels),
                    None if window.seen_from_behind(eye) => Side::Back,
                    None => Side::Front,
                };
                let on = Window { centre: window.centre + (model.w.truncate() - window.centre), ..*window };
                self.place_label(label, panel.label.per_pixel, view, &on, side, alpha * panel.words);
                list.push((Drawn::Waiting(index), key + POPUP_SORT_EPSILON));
            }
        }
    }

    fn prepare_back_label(&self, id: &ObjectId, view: &View, look: &Look, alpha: f32) -> Option<Drawn> {
        let index = self.backs.iter().position(|(qid, _)| qid == id)?;
        self.place_label(&self.backs[index].1, LABEL_SCALE as f32, view, &look.window, Side::Back, alpha);
        Some(Drawn::Label(index))
    }

    /// Places an app's icon and name on one side of a window, no larger than the window leaves room
    /// for. `scale` is label pixels to one of the window's.
    fn place_label(&self, quad: &TexturedQuad, scale: f32, view: &View, window: &Window, side: Side, alpha: f32) {
        let size = [quad.width, quad.height].map(|px| px as f32 / scale * window.pixel);
        let fit = (window.size[0] * LABEL_ROOM / size[0]).min(window.size[1] * LABEL_ROOM / size[1]).min(1.0);
        let (lift, turn, whole) = match side {
            Side::Front => (POPUP_LIFT, 0.0, None),
            Side::Back => (-POPUP_LIFT, 180.0, None),
            // Any nearer, and it would be drawn larger than it is.
            Side::Glass(whole) => (0.0, 0.0, whole),
        };
        // From the window's top left corner, on whole pixels of the screen.
        let off = |i: usize| {
            let Some(unit) = whole.map(|per| window.pixel / per) else { return 0.0 };
            let edge = (window.size[i] - size[i] * fit) / 2.0 / unit;
            (edge.round() - edge) * unit
        };
        let aside = window.rotation * Vector3::new(off(0), -off(1), lift);
        let model = Matrix4::from_translation(window.centre + aside)
            * Matrix4::from(window.rotation)
            * Matrix4::from_angle_y(cgmath::Deg(turn))
            * Matrix4::from_nonuniform_scale(size[0] * fit, size[1] * fit, 1.0);
        let uniform = QuadUniform { model: model.into(), ..QuadUniform::flat(view.view_proj * model, quad, alpha) };
        self.queue.write_buffer(&quad.uniform_buffer, 0, bytemuck::cast_slice(&[uniform]));
    }

    /// Puts the chosen window's name under it, as large on the screen however far it is; on one
    /// that fills a monitor, inside its bottom edge.
    fn prepare_name(&self, view: &View, screen: &Screen, window: &Matrix4<f32>, raised: bool) -> Option<Drawn> {
        const BELOW: f32 = 10.0;
        let (_, quad) = self.choice.as_ref()?;
        let shown = Window::drawn(window, 1);
        let pixel = -view.nearness(window) * screen.pixel;
        let size = [quad.width, quad.height].map(|px| px as f32 / LABEL_SCALE as f32 * pixel);
        let down = shown.size[1] / 2.0 + (size[1] / 2.0 + BELOW * pixel) * if raised { -1.0 } else { 1.0 };
        let model = Matrix4::from_translation(shown.centre - shown.up() * down)
            * Matrix4::from(shown.rotation)
            * Matrix4::from_nonuniform_scale(size[0], size[1], 1.0);
        let uniform = QuadUniform { model: model.into(), ..QuadUniform::flat(view.view_proj * model, quad, self.choice_dim) };
        self.queue.write_buffer(&quad.uniform_buffer, 0, bytemuck::cast_slice(&[uniform]));
        Some(Drawn::Name)
    }

    /// Puts the name of what you're choosing on the screen itself, below all of `around`.
    fn prepare_name_below(&self, view: &View, target: &RenderTarget, around: &[Matrix4<f32>]) -> Option<Drawn> {
        const BELOW: f32 = 16.0;
        const INSIDE: f32 = 12.0;
        let (_, quad) = self.choice.as_ref().filter(|(choice, _)| choice.below_all_on.as_deref() == Some(target.name))?;
        let (w, h) = target.logical();
        let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];
        let seen = around.iter().flat_map(|model| corners.map(|(x, y)| view.view_proj * model * Vector4::new(x, y, 0.0, 1.0)));
        let seen = seen.filter(|at| at.w > 1e-3).map(|at| [(at.x / at.w + 1.0) / 2.0 * w, (1.0 - at.y / at.w) / 2.0 * h]);
        let across = seen.fold(None, |all: Option<[f32; 3]>, [x, y]| {
            let [left, right, bottom] = all.unwrap_or([x, x, y]);
            Some([left.min(x), right.max(x), bottom.max(y)])
        });
        // An empty one: about where its first window will stand.
        let [left, right, bottom] = across.unwrap_or([0.0, w, h / 2.0]);
        let size = [quad.width, quad.height].map(|px| px as f32 / LABEL_SCALE as f32);
        let within = |at: f32, side: f32, whole: f32| at.min(whole - side - INSIDE).max(INSIDE);
        let x = within((left + right - size[0]) / 2.0, size[0], w);
        let y = within(bottom + BELOW, size[1], h);
        let scale = target.scale.max(0.1) as f32;
        let pixel = |at: f32| (at * scale).round() / scale;
        let mvp = hud_mvp([pixel(x), pixel(y), size[0], size[1]], w, h);
        self.queue.write_buffer(&quad.uniform_buffer, 0, bytemuck::cast_slice(&[QuadUniform::flat(mvp, quad, self.choice_dim)]));
        Some(Drawn::Name)
    }

    /// Writes the layer-shell surfaces' uniforms; returns their quads, back to front.
    fn prepare_layers(&self, target: &RenderTarget) -> Vec<usize> {
        let (screen_w, screen_h) = target.logical();
        let mut hud_list: Vec<usize> = Vec::new();
        for entry in self.hud_layout.iter().filter(|e| e.output == target.name) {
            let Some(idx) = self.quads.iter().position(|(qid, _)| *qid == entry.id) else {
                continue;
            };
            let quad = &self.quads[idx].1.quad;
            let mvp = hud_mvp(entry.rect, screen_w, screen_h);
            self.queue.write_buffer(&quad.uniform_buffer, 0, bytemuck::cast_slice(&[QuadUniform::flat(mvp, quad, 1.0)]));
            hud_list.push(idx);
        }
        hud_list
    }

    fn prepare_orb(&self, size: (u32, u32)) {
        let Some(frame) = &self.orb_frame else { return };
        let screen = [size.0.max(1) as f32, size.1.max(1) as f32];
        self.gap_line_pipeline.prepare(&self.queue, &self.gap_lines, screen, self.hud.scale);
        self.queue.write_buffer(
            &self.orb_pipeline.uniform_buffer,
            0,
            bytemuck::cast_slice(&[spatil_shell::frame::uniform(frame, &self.orb, screen, self.hud.scale)]),
        );
    }

    fn draw_shadows(&self, encoder: &mut wgpu::CommandEncoder, view: &View, windows: &Windows) {
        self.queue.write_buffer(
            &self.shadow_pipeline.light_uniform_buffer,
            0,
            bytemuck::cast_slice(&[LightUniform {
                view_proj: view.light_view_proj.into(),
            }]),
        );

        let mut shadow_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Shadow Pass"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.shadow_map.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });
        shadow_pass.set_pipeline(&self.shadow_pipeline.pipeline);
        shadow_pass.set_bind_group(0, &self.shadow_pipeline.light_bind_group, &[]);
        self.hud.quads.bind(&mut shadow_pass);
        for (drawn, _) in windows.ambient.iter().chain(&windows.fading).chain(&windows.lit) {
            let shadow = match drawn {
                Drawn::Surface(idx) => &self.quads[*idx].1.shadow_bind_group,
                Drawn::Plate(idx) => &self.waiting[*idx].plate.shadow_bind_group,
                _ => continue,
            };
            self.hud.quads.draw(&mut shadow_pass, 1, shadow);
        }
    }

    fn prepare_grid(&self, view: &View, opacity: f32) {
        self.queue.write_buffer(
            &self.grid_pipeline.uniform_buffer,
            0,
            bytemuck::cast_slice(&[GridUniform {
                inv_view_proj: view.inv_view_proj.into(),
                light_view_proj: view.light_view_proj.into(),
                camera_eye: [view.eye.x, view.eye.y, view.eye.z, 1.0],
                grid_color: self.strata.grid_color,
                void_color: self.strata.void_color,
                axis_color: self.strata.axis_color,
                grid_extent: self.strata.grid_extent,
                grid_level: self.strata.grid_level,
                grid_spacing: self.strata.grid_spacing,
                fog_density: self.strata.fog_density,
                enable_shadows: if self.strata.enable_shadows { 1.0 } else { 0.0 },
                opacity,
                _pad: [0.0; 2],
            }]),
        );
    }

    fn submit_frame(&mut self, frame: wgpu::CommandBuffer) {
        self.unsent = Default::default();
        #[cfg(feature = "fence-race")]
        if let Some(race) = self.fence_race.as_mut() {
            return race.submit(&self.device, &self.queue, frame);
        }
        self.queue.submit([frame]);
    }

    /// The screen is off. Black, so a lock asked for meanwhile is safe to confirm.
    fn render_off(&mut self, target: &RenderTarget) -> FrameDraw {
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Off Encoder") });
        {
            let _pass = begin_pass(&mut encoder, "Off Pass", target.view, target.depth, [0.0, 0.0, 0.0, 1.0]);
        }
        self.queue.submit(std::iter::once(encoder.finish()));
        FrameDraw { locked: target.lock.is_some(), solid: true, off: true, ..FrameDraw::default() }
    }

    fn prepare_backdrop(&self, dim: f32) {
        let [r, g, b, _] = self.interaction.backdrop_dim_color;
        self.queue.write_buffer(
            &self.backdrop_pipeline.uniform_buffer,
            0,
            bytemuck::cast_slice(&[BackdropUniform { color: [r, g, b, dim] }]),
        );
    }

    fn prepare_particles(&self, view: &View, camera: &Camera, field_alpha: f32) {
        let forward = camera.forward();
        let right = forward.cross(camera.up).normalize();
        let cam_up = right.cross(forward);
        self.queue.write_buffer(
            &self.particle_pipeline.uniform_buffer,
            0,
            bytemuck::cast_slice(&[ParticleUniform {
                view_proj: view.view_proj.into(),
                camera_right: [right.x, right.y, right.z, 0.0],
                camera_up: [cam_up.x, cam_up.y, cam_up.z, 0.0],
                camera_eye: [camera.eye.x, camera.eye.y, camera.eye.z, 1.0],
                bg_color: self.aether.void_color,
                color: self.aether.particle_color,
                size: self.aether.particle_size,
                fog_density: self.aether.fog_density,
                field_alpha,
                reach: self.aether.field[2],
            }]),
        );
    }

    fn draw_particles(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.particle_pipeline.pipeline);
        pass.set_bind_group(0, &self.particle_pipeline.uniform_bind_group, &[]);
        pass.set_vertex_buffer(0, self.particle_instances.slice(..));
        pass.draw(0..6, 0..self.particle_drawn);
    }

    fn draw_windows(&self, pass: &mut wgpu::RenderPass<'_>, pipeline: &wgpu::RenderPipeline, windows: &[(Drawn, f32)]) {
        if windows.is_empty() {
            return;
        }
        pass.set_pipeline(pipeline);
        self.hud.quads.bind(pass);
        for &(drawn, _) in windows {
            let bind_group = match drawn {
                Drawn::Surface(idx) => &self.quads[idx].1.quad.bind_group,
                Drawn::Label(idx) => &self.backs[idx].1.bind_group,
                Drawn::Name => match &self.choice {
                    Some((_, name)) => &name.bind_group,
                    None => continue,
                },
                Drawn::Plate(idx) => &self.waiting[idx].plate.quad.bind_group,
                Drawn::Waiting(idx) => match self.waiting[idx].picture() {
                    Some(label) => &label.bind_group,
                    None => continue,
                },
                Drawn::Frozen(idx) => match &self.frozen_lines[idx].picture {
                    Some(picture) => &picture.bind_group,
                    None => continue,
                },
            };
            self.hud.quads.draw(pass, 0, bind_group);
        }
    }

    fn draw_grid(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.grid_pipeline.pipeline);
        pass.set_bind_group(0, &self.grid_pipeline.uniform_bind_group, &[]);
        pass.set_bind_group(1, &self.grid_pipeline.shadow_bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn draw_backdrop(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.backdrop_pipeline.pipeline);
        pass.set_bind_group(0, &self.backdrop_pipeline.uniform_bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn draw_layers(&self, pass: &mut wgpu::RenderPass<'_>, layers: &[usize]) {
        if layers.is_empty() {
            return;
        }
        pass.set_pipeline(&self.hud.quads.pipeline);
        self.hud.quads.bind(pass);
        for &idx in layers {
            self.hud.quads.draw(pass, 0, &self.quads[idx].1.quad.bind_group);
        }
    }

    fn draw_orb(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.orb_frame.is_none() {
            return;
        }
        self.gap_line_pipeline.draw(pass, &self.gap_lines);
        pass.set_pipeline(&self.orb_pipeline.pipeline);
        pass.set_bind_group(0, &self.orb_pipeline.uniform_bind_group, &[]);
        pass.draw(0..6, 0..1);
    }

    fn cursor_quad(&self) -> Option<&TexturedQuad> {
        self.cursor_texture(&self.cursor_draw.as_ref()?.source)
    }

    pub(super) fn cursor_texture(&self, source: &CursorSource) -> Option<&TexturedQuad> {
        match source {
            CursorSource::Theme(key) => self.cursor_images.get(key),
            CursorSource::Surface(id) => self.quads.iter().find(|(qid, _)| qid == id).map(|(_, q)| &q.quad),
        }
    }

    /// Writes the cursor quad's uniform; false when there is nothing to draw.
    pub(super) fn prepare_cursor(&self, target: &RenderTarget) -> bool {
        let (Some(draw), Some(quad)) = (self.cursor_draw.as_ref(), self.cursor_quad()) else {
            return false;
        };
        let (ox, oy) = target.origin;
        let corners = draw.corners.map(|[x, y]| [x - ox, y - oy]);
        let (w, h) = target.logical();
        let mvp = projected_mvp(corners, w, h);
        self.queue.write_buffer(
            &quad.uniform_buffer,
            0,
            bytemuck::cast_slice(&[QuadUniform::flat(mvp, quad, draw.alpha)]),
        );
        true
    }

    pub(super) fn draw_cursor(&self, pass: &mut wgpu::RenderPass<'_>, size: (u32, u32)) {
        let Some(quad) = self.cursor_quad() else { return };
        pass.set_scissor_rect(0, 0, size.0, size.1);
        pass.set_pipeline(&self.hud.quads.pipeline);
        self.hud.quads.bind(pass);
        self.hud.quads.draw(pass, 0, &quad.bind_group);
    }

    /// Uploads the multiplier; false when it is white and the pass can be skipped.
    pub(super) fn prepare_night_light(&self) -> bool {
        let [r, g, b] = self.night_light;
        if [r, g, b].iter().all(|c| *c >= 1.0 - 1.0 / 512.0) {
            return false;
        }
        self.queue.write_buffer(
            &self.night_light_pipeline.uniform_buffer,
            0,
            bytemuck::cast_slice(&[NightLightUniform { mult: [r, g, b, 1.0] }]),
        );
        true
    }

    /// Last in the pass, so it covers windows, HUD and cursor alike.
    pub(super) fn draw_night_light(&self, pass: &mut wgpu::RenderPass<'_>, active: bool, size: (u32, u32)) {
        if !active {
            return;
        }
        pass.set_scissor_rect(0, 0, size.0.max(1), size.1.max(1));
        pass.set_pipeline(&self.night_light_pipeline.pipeline);
        pass.set_bind_group(0, &self.night_light_pipeline.uniform_bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
#[path = "../tests/renderer/frame.rs"]
mod dim_tests;
