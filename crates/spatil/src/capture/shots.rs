//! Spatil's own pictures: of a screen, a piece of one, a window, or a workspace from above.

use std::path::PathBuf;

use hecs::Entity;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::utils::Transform as Turn;
use spatil_hud::render::HudContents;
use spatil_hud::render::snapshot::{encode_png, rgba_rows, see_through_rows};
use spatil_world::overlook::look_over;

use super::orders::{Asker, Order, Picture, Source};
use super::{Kind, Outcome, Saved, create_unique, pictures_dir, stamp_now};
use crate::renderer::RenderTarget;
use crate::scene::animation::AnimSnapshot;
use crate::scene::components::{Popup, Tethered, Transform, WaylandSurface};
use crate::scene::systems::update_world_matrices;
use crate::state::SpatilState;
use crate::state::switching::Stop;

#[derive(Debug, Clone, PartialEq)]
pub enum Of {
    /// A screen exactly as it is drawn, with the cursor and all that the shell shows.
    Everything { output: String, named: bool },
    /// A screen without what the shell is saying.
    Screen(String),
    /// A piece of a picture that was taken before.
    Piece { of: wgpu::Texture, piece: [u32; 4] },
    Window(ObjectId),
    Workspace { number: u32, output: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub of: Of,
    pub cursor: bool,
    /// Onto the clipboard too.
    pub copy: bool,
}

/// What becomes of a picture once the GPU has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Own {
    /// The file's name without its ending.
    base: String,
    see_through: bool,
    copy: bool,
}

/// A picture on its way to a file.
struct Developing {
    own: Own,
    folder: PathBuf,
    padded: Vec<u8>,
    size: (u32, u32),
    padded_row: u32,
    format: wgpu::TextureFormat,
}

impl Developing {
    fn run(self) -> Result<Saved, String> {
        use std::io::Write;
        let rows = if self.own.see_through { see_through_rows } else { rgba_rows };
        let rgba = rows(&self.padded, self.size.0, self.padded_row, self.format)?;
        let mut png = Vec::new();
        encode_png(&mut png, self.size.0, self.size.1, &rgba)?;
        std::fs::create_dir_all(&self.folder).map_err(|e| format!("{}: {e}", self.folder.display()))?;
        let (mut file, path) = create_unique(&self.folder, &self.own.base, ".png")?;
        file.write_all(&png).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Saved { path, copy: self.own.copy.then_some(png) })
    }
}

/// What a bare picture leaves out, to put back after it.
struct Aside {
    hud: HudContents,
    orb: Option<spatil_shell::frame::OrbFrame>,
    idle_dim: f32,
}

/// How often a workspace is looked at again with its name in view.
const NAME_TRIES: usize = 4;

impl SpatilState {
    /// Takes `shot` with the next frame. Its outcome comes as a notice and an event.
    pub fn take_shot(&mut self, shot: Shot) {
        self.wake("a picture is wanted");
        if let Err(why) = self.may_capture() {
            return self.shot_failed(why);
        }
        if !self.capture.shots.contains(&shot) {
            self.capture.shots.push(shot);
        }
    }

    pub(crate) fn shot_failed(&mut self, why: String) {
        self.capture_finished(Outcome { kind: Kind::Screenshot, result: Err(why) });
    }

    /// Draws the pictures that wait. True: it did.
    pub(super) fn serve_shots(&mut self) -> bool {
        let mut drew = false;
        for shot in std::mem::take(&mut self.capture.shots) {
            // The others are still dark from choosing it.
            if matches!(shot.of, Of::Workspace { .. }) && self.wgpu_state.choice_dim > 0.0 && !self.session_locked() {
                self.capture.shots.push(shot);
                continue;
            }
            match self.may_capture().and_then(|()| self.draw_shot(shot)) {
                Ok(()) => drew = true,
                Err(why) => self.shot_failed(why),
            }
        }
        drew
    }

    fn draw_shot(&mut self, shot: Shot) -> Result<(), String> {
        let Shot { of, cursor, copy } = shot;
        let mut base = format!("spatil-{}", stamp_now());
        if let Of::Everything { output, named: true } = &of {
            base = format!("{base}-{output}");
        }
        let own = Own { base, copy, see_through: matches!(of, Of::Window(_)) };
        let order = |source: Source, piece: [u32; 4]| Order {
            source,
            of_cursor: false,
            piece,
            turned: false,
            cursor,
            size: (piece[2], piece[3]),
            buffer: None,
            asker: Asker::Own(own),
            held: false,
        };
        let name = match of {
            Of::Window(id) => {
                let picture = self.window_picture(&id, cursor).ok_or("the window is gone")?;
                let (w, h) = picture.size;
                self.fill_order(order(Source::Window(id), [0, 0, w, h]), &Picture::Flat(&picture));
                return Ok(());
            }
            Of::Piece { of, piece } => {
                let view = of.create_view(&wgpu::TextureViewDescriptor::default());
                let size = (of.width(), of.height());
                let picture = Picture::Frame { texture: &of, view: &view, size, transform: Turn::Normal };
                self.fill_order(order(Source::Output(String::new()), piece), &picture);
                return Ok(());
            }
            Of::Everything { ref output, .. } | Of::Screen(ref output) | Of::Workspace { ref output, .. } => output.clone(),
        };
        let index = self.outputs.index_of(&name).ok_or(format!("no output called {name}"))?;
        let size = self.outputs.get(index).map(|s| s.render_size).unwrap_or_default();
        let texture = self.capture.orders.blank(&self.wgpu_state, size);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        match of {
            Of::Everything { .. } => self.draw_whole(index, &view),
            Of::Workspace { number, .. } => self.draw_workspace(index, number, &view)?,
            _ => self.draw_bare(index, &view, cursor),
        }
        let picture = Picture::Frame { texture: &texture, view: &view, size, transform: Turn::Normal };
        self.fill_order(order(Source::Output(name), [0, 0, size.0, size.1]), &picture);
        self.capture.orders.spare(texture);
        Ok(())
    }

    /// The screen's frame again, with the cursor in it even while the screen shows that itself.
    pub(super) fn draw_whole(&mut self, index: usize, view: &wgpu::TextureView) {
        let gpu = &mut self.wgpu_state;
        let cursor = gpu.cursor_plane_draw.clone().or_else(|| gpu.cursor_draw.clone());
        let shown = std::mem::replace(&mut gpu.cursor_draw, cursor);
        self.draw_output(index, view);
        self.wgpu_state.cursor_draw = shown;
    }

    /// Output `index` as a picture of it: no card, banner or hint, no night light, and the cursor
    /// only when asked for.
    pub(super) fn draw_bare(&mut self, index: usize, view: &wgpu::TextureView, cursor: bool) {
        // An open drawer is what you're looking at, and so is the note in the place of a question for a password.
        let aside = (!self.shell.drawer.out() && !self.shell.password.out()).then(|| self.leave_orb_alone());
        self.with_target(index, view, false, |gpu, world, target| gpu.render(world, target));
        if let Some(aside) = aside {
            let gpu = &mut self.wgpu_state;
            gpu.hud.swap_contents(aside.hud);
            (gpu.orb_frame, gpu.idle_dim) = (aside.orb, aside.idle_dim);
        }
        if cursor {
            self.with_target(index, view, true, |gpu, _, target| {
                let cursor = gpu.cursor_plane_draw.clone().or_else(|| gpu.cursor_draw.clone());
                gpu.paint_over(target, cursor, false)
            });
        }
    }

    fn leave_orb_alone(&mut self) -> Aside {
        let (orb, text_runs) = self.shell.orb_alone();
        let gpu = &mut self.wgpu_state;
        Aside {
            hud: gpu.hud.swap_contents(HudContents { text_runs, ..HudContents::default() }),
            orb: std::mem::replace(&mut gpu.orb_frame, orb),
            idle_dim: std::mem::replace(&mut gpu.idle_dim, 0.0),
        }
    }

    /// A workspace from where choosing it would put you, with every window in its place; you stay
    /// where you are.
    fn draw_workspace(&mut self, index: usize, number: u32, view: &wgpu::TextureView) -> Result<(), String> {
        let (mut sight, windows) = self.sight_of(Stop::Village(number)).ok_or("the workspace is gone")?;
        let others: Vec<_> = self.villages.everyone().into_iter().filter(|w| !windows.contains(w)).collect();
        let others: Vec<_> = others.into_iter().filter_map(|w| self.landing_window(w)).collect();
        let screens = self.screens();
        let screen = *screens.get(index).ok_or("no such screen")?;
        let mut camera = self.outputs.get(index).map(|slot| slot.camera).ok_or("no such screen")?;
        let marks = sight.marks.len();
        // Its name turns to you and grows with the distance, so where it lies is known from there only.
        for _ in 0..NAME_TRIES {
            let pose = look_over(&sight, None, &others, None, &screen).ok_or("the workspace doesn't fit on the screen")?;
            pose.aim(&mut camera, self.wgpu_state.working_distance());
            sight.marks.truncate(marks);
            sight.marks.extend(self.wgpu_state.name_corners(number, &camera));
        }

        let moved = self.everything_home();
        let gpu = &mut self.wgpu_state;
        let choice = gpu.choice.take();
        let (focused, choosing) = (gpu.focused_surface.take(), std::mem::take(&mut gpu.choosing));
        self.with_target(index, view, false, |gpu, world, target| {
            gpu.render(world, &RenderTarget { camera: &camera, veil: 0.0, hud: false, world_only: true, off: false, ..*target })
        });
        let gpu = &mut self.wgpu_state;
        (gpu.choice, gpu.focused_surface, gpu.choosing) = (choice, focused, choosing);
        for (window, stood, visible) in moved {
            if let Ok((transform, surface)) = self.world.query_one_mut::<(&mut Transform, &mut WaylandSurface)>(window) {
                stood.apply_to(transform);
                surface.visible = visible;
            }
        }
        update_world_matrices(&mut self.world);
        Ok(())
    }

    /// Puts every window where it rests, and hides those that are nowhere in the world. Returns how
    /// they were.
    fn everything_home(&mut self) -> Vec<(Entity, AnimSnapshot, bool)> {
        let windows: Vec<Entity> =
            self.world.query::<(&Transform, &WaylandSurface)>().without::<&Popup>().without::<&Tethered>().iter().map(|(e, _)| e).collect();
        let homes: Vec<_> = windows.into_iter().map(|window| (window, self.home(window))).collect();
        let mut before = Vec::new();
        for (window, home) in homes {
            let Ok((transform, surface)) = self.world.query_one_mut::<(&mut Transform, &mut WaylandSurface)>(window) else { continue };
            before.push((window, AnimSnapshot::of(transform), surface.visible));
            match home {
                Some(home) => home.apply_to(transform),
                None => surface.visible = false,
            }
        }
        update_world_matrices(&mut self.world);
        before
    }

    /// The GPU has the picture: a thread makes a file of it.
    pub(super) fn develop(&mut self, own: Own, padded: Vec<u8>, readback: &spatil_hud::render::snapshot::Readback) {
        let developing = Developing {
            own,
            folder: pictures_dir(&self.config.capture),
            padded,
            size: (readback.width, readback.height),
            padded_row: readback.padded_row,
            format: readback.format,
        };
        self.off_the_loop(Kind::Screenshot, move || developing.run());
    }
}
