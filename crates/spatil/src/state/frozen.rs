//! Apps that don't answer: who is asked for a sign of life, and what you can do about one that gives none.

use std::time::{Duration, Instant};

use hecs::Entity;
use smithay::backend::input::ButtonState;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::reexports::calloop::channel::{Event, Sender, channel};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::{ClientId, DisconnectReason, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use smithay::wayland::shell::xdg::{ShellClient, ToplevelSurface};
use smithay::wayland::shell::PingError;
use spatil_hud::{time, tone};
use spatil_world::landing::Window;

use crate::handlers::foreign_toplevel_list::title_and_app_id;
use crate::input::raycast::{cursor_ray, plane_point, raycast_entity};
use crate::redraw::Next;
use crate::scene::components::{OnGlass, Popup, Presentation, Transform, WaylandSurface};
use crate::state::SpatilState;
use crate::state::frozen_plate::{Choice, Look, Plate, also_closes, draw, place};
use crate::state::jobs::step_to;

/// Looked at later than this after an app's time was up, Spatil itself was away: the app gets its time again.
const LATE: Duration = Duration::from_millis(500);
/// An answer may wait to be read behind what kept Spatil busy.
const DOUBT: Duration = Duration::from_millis(100);
/// In the world it is this much larger, to be read from where you stand.
const LARGER: f32 = 3.0;
const WORLD_SCALE_OF_PICTURE: f32 = 2.0;
/// The longest name of another window in its words, in letters.
const LONGEST_NAME: usize = 28;
const KEYS: &str = "Arrows choose \u{00B7} Enter takes it \u{00B7} Esc leaves it";

/// How long an app has left to answer.
#[derive(Debug, Clone, PartialEq)]
struct Asked {
    due: Instant,
    doubt: bool,
    frozen: bool,
}

impl Asked {
    fn new(now: Instant, silent: Duration) -> Self {
        Self { due: now + silent, doubt: false, frozen: false }
    }

    /// When to look again; None once it is frozen.
    fn look(&mut self, now: Instant, silent: Duration) -> Option<Instant> {
        if self.frozen {
            return None;
        }
        if now >= self.due {
            match (now > self.due + LATE, self.doubt) {
                (true, _) => *self = Self::new(now, silent),
                (false, false) => (self.doubt, self.due) = (true, now + DOUBT),
                (false, true) => {
                    self.frozen = true;
                    return None;
                }
            }
        }
        Some(self.due)
    }
}

struct App {
    client: ClientId,
    asked: Asked,
    /// You chose to wait for it.
    left_alone: bool,
    name: String,
}

/// The line on one of its windows.
struct Line {
    window: Entity,
    id: ObjectId,
    /// What its picture shows, and what is being drawn.
    shows: Option<Look>,
    drawing: Option<Look>,
    size: [f32; 2],
    buttons: [[f32; 4]; 2],
    shown: f32,
    larger: f32,
}

#[derive(Default)]
pub struct Frozen {
    apps: Vec<App>,
    lines: Vec<Line>,
    /// The window whose buttons have the keys.
    keys: Option<(Entity, Choice)>,
    lit: Option<(Entity, Choice)>,
    /// What the left button went down on, and every button that went down on a line.
    pressed: Option<(Entity, Choice)>,
    held: Vec<u32>,
    drawn: Option<Sender<(ObjectId, Look, Option<Plate>)>>,
}

pub(crate) enum FrozenKey {
    Other,
    Take,
    Leave,
    Nothing,
}

/// A user's name for a window, short enough for a line.
fn shortened(name: &str) -> String {
    match name.char_indices().nth(LONGEST_NAME) {
        Some((end, _)) => format!("{}\u{2026}", name[..end].trim_end()),
        None => name.to_string(),
    }
}

impl SpatilState {
    /// You did something with one of its windows: does the app still react?
    pub(crate) fn ask_for_a_sign(&mut self, surface: &WlSurface) {
        let Some((silent, client)) = self.config.apps.silent().zip(surface.client()) else { return };
        let client = client.id();
        // One program answers for every X11 app, whatever they do.
        if self.frozen.apps.iter().any(|app| app.client == client) || self.is_x11(surface) {
            return;
        }
        let Some(shell) = self.toplevels.iter().find(|t| t.wl_surface().client().is_some_and(|c| c.id() == client)).map(|t| t.client()) else { return };
        let known = shell.with_data(|data| data.insert_if_missing_threadsafe(|| client.clone()));
        // One that still owes an answer from before is as silent as one asked now.
        if known.is_err() || matches!(shell.send_ping(SERIAL_COUNTER.next_serial()), Err(PingError::DeadSurface)) {
            return;
        }
        let asked = Asked::new(Instant::now(), silent);
        self.wake_at(asked.due, "an app that doesn't answer");
        self.frozen.apps.push(App { client, asked, left_alone: false, name: String::new() });
    }

    pub(crate) fn sign_of_life(&mut self, shell: &ShellClient) {
        let Ok(Some(client)) = shell.with_data(|data| data.get::<ClientId>().cloned()) else { return };
        let Some(at) = self.frozen.apps.iter().position(|app| app.client == client) else { return };
        let app = self.frozen.apps.swap_remove(at);
        if app.asked.frozen {
            tracing::info!("{} answers again", app.name);
            self.wake("an app answers again");
        }
    }

    pub(crate) fn is_frozen(&self, client: &ClientId) -> bool {
        self.frozen.apps.iter().any(|app| app.client == *client && app.asked.frozen)
    }

    /// Asks an app to close a window, as its own close button does.
    pub(crate) fn ask_to_close(&mut self, toplevel: &ToplevelSurface) {
        toplevel.send_close();
        self.ask_for_a_sign(toplevel.wl_surface());
    }

    /// The close key: on a window that doesn't answer it gives the keys to its buttons. False if it does.
    pub(crate) fn close_by_key(&mut self, surface: &WlSurface) -> bool {
        let Some(client) = surface.client().map(|client| client.id()) else { return false };
        let Some(app) = self.frozen.apps.iter_mut().find(|app| app.client == client && app.asked.frozen) else { return false };
        app.left_alone = false;
        let window = self.world.query::<&WaylandSurface>().iter().find(|(_, s)| s.id == surface.id()).map(|(entity, _)| entity);
        if self.frozen.keys.is_none() {
            self.frozen.keys = window.map(|window| (window, Choice::Wait));
        }
        window.is_some()
    }

    /// The computer slept: nobody could answer.
    pub(crate) fn ask_again_after_sleep(&mut self) {
        let Some(silent) = self.config.apps.silent() else { return };
        for app in self.frozen.apps.iter_mut().filter(|app| !app.asked.frozen) {
            app.asked = Asked::new(Instant::now(), silent);
        }
    }

    pub(crate) fn tick_frozen(&mut self, dt_ms: f32) -> Next {
        if self.frozen.apps.is_empty() && self.frozen.lines.is_empty() {
            return Next::Rest;
        }
        let silent = self.config.apps.silent();
        let clients: Vec<ClientId> = self.toplevels.iter().filter_map(|t| Some(t.wl_surface().client()?.id())).collect();
        self.frozen.apps.retain(|app| silent.is_some() && clients.contains(&app.client));
        let (now, mut next, mut news) = (Instant::now(), Next::Rest, Vec::new());
        for app in &mut self.frozen.apps {
            let was = app.asked.frozen;
            next = next.or(Next::at(app.asked.look(now, silent.unwrap_or_default())));
            if app.asked.frozen && !was {
                news.push(app.client.clone());
            }
        }
        for client in news {
            self.name_frozen(client);
        }
        let marked = self.frozen_windows();
        self.follow_lines(&marked, dt_ms).or(next)
    }

    fn name_frozen(&mut self, client: ClientId) {
        let window = self.windows_of(&client).into_iter().next();
        let name = window.map(|(window, _)| self.name_of_app(window)).unwrap_or_default();
        tracing::info!("{name} doesn't answer");
        if let Some(app) = self.frozen.apps.iter_mut().find(|app| app.client == client) {
            app.name = name;
        }
    }

    fn windows_of(&self, client: &ClientId) -> Vec<(Entity, WlSurface)> {
        let of = |surface: &WlSurface| surface.client().is_some_and(|c| c.id() == *client) && self.toplevels.iter().any(|t| t.wl_surface() == surface);
        let mut windows = self.world.query::<&WaylandSurface>().without::<&Popup>();
        let mut windows: Vec<_> = windows.iter().filter(|(_, s)| !s.closing && of(&s.surface)).map(|(entity, s)| (s.window_id, entity, s.surface.clone())).collect();
        windows.sort_by_key(|(number, ..)| *number);
        windows.into_iter().map(|(_, entity, surface)| (entity, surface)).collect()
    }

    /// Every window to mark, with its app and the names of the others that would go with it.
    fn frozen_windows(&self) -> Vec<(Entity, String, Vec<String>)> {
        let mut out = Vec::new();
        for app in self.frozen.apps.iter().filter(|app| app.asked.frozen && !app.left_alone) {
            let windows = self.windows_of(&app.client);
            for (entity, _) in &windows {
                if !self.world.get::<&WaylandSurface>(*entity).is_ok_and(|s| s.visible) {
                    continue;
                }
                let title = |surface: &WlSurface| Some(title_and_app_id(surface).0).filter(|title| !title.is_empty()).unwrap_or_else(|| app.name.clone());
                let others = windows.iter().filter(|(other, _)| other != entity).map(|(_, surface)| shortened(&title(surface))).collect();
                out.push((*entity, app.name.clone(), others));
            }
        }
        out
    }

    fn follow_lines(&mut self, marked: &[(Entity, String, Vec<String>)], dt_ms: f32) -> Next {
        let is_marked = |window: Entity| marked.iter().any(|(entity, ..)| *entity == window);
        let focused = self.focused_window();
        self.frozen.keys.take_if(|(window, _)| !is_marked(*window) || focused != Some(*window));
        self.frozen.lit.take_if(|(window, _)| !is_marked(*window));
        for (window, ..) in marked {
            if self.frozen.lines.iter().any(|line| line.window == *window) {
                continue;
            }
            let Ok(id) = self.world.get::<&WaylandSurface>(*window).map(|s| s.id.clone()) else { continue };
            let larger = if self.is_raised(self.family_root(*window)) { 1.0 } else { LARGER } * self.config.seeing.size;
            self.wgpu_state.add_frozen(id.clone());
            self.frozen.lines.push(Line { window: *window, id, shows: None, drawing: None, size: [1.0; 2], buttons: [[0.0; 4]; 2], shown: 0.0, larger });
        }
        let (still, hint) = (self.config.reduced_motion(), self.keys_for("close_window").map(|keys| format!("{keys} to choose with the keys")));
        let step = if self.config.animation.enabled { dt_ms / time::FADE } else { 1.0 };
        let (mut moves, mut lines) = (false, std::mem::take(&mut self.frozen.lines));
        lines.retain_mut(|line| {
            let root = self.family_root(line.window);
            let raised = self.is_raised(root);
            let output = self.world.get::<&Presentation>(root).map(|p| p.output.clone()).or(self.world.get::<&OnGlass>(root).map(|on| on.output.clone())).ok();
            let scale = output.as_deref().and_then(|name| self.outputs.by_name(name)).map_or(1.0, |slot| slot.scale as f32);
            let found = marked.iter().find(|(entity, ..)| *entity == line.window);
            if let Some((_, app, others)) = found {
                let keys = self.frozen.keys.filter(|(window, _)| *window == line.window).map(|(_, choice)| choice);
                let help = match keys {
                    Some(_) => Some(KEYS.to_string()),
                    None => hint.clone().filter(|_| raised && focused == Some(line.window)),
                };
                let look = Look {
                    app: app.clone(),
                    small: also_closes(others).into_iter().chain(help).collect(),
                    ring: keys,
                    lit: self.frozen.lit.filter(|(window, _)| *window == line.window).map(|(_, choice)| choice),
                    held: self.frozen.pressed.filter(|(window, _)| *window == line.window).map(|(_, choice)| choice),
                    font: self.config.shell.font.clone(),
                    tones: tone::Look::worn(),
                    scale: if raised { scale * self.config.seeing.size } else { WORLD_SCALE_OF_PICTURE },
                };
                if line.shows.as_ref() != Some(&look) && line.drawing.as_ref() != Some(&look) {
                    line.drawing = Some(look.clone());
                    self.draw_line(line.id.clone(), look);
                }
            }
            let there = found.is_some() && line.shows.is_some();
            moves |= step_to(&mut line.shown, if there { 1.0 } else { 0.0 }, step);
            let larger = if raised { 1.0 } else { LARGER } * self.config.seeing.size;
            moves |= step_to(&mut line.larger, larger, if still { f32::INFINITY } else { step * LARGER });
            self.wgpu_state.place_frozen(&line.id, output.filter(|_| raised).as_deref(), line.shown, line.larger, line.size, scale);
            found.is_some() || line.shown > 0.0
        });
        self.frozen.lines = lines;
        let left: Vec<ObjectId> = self.frozen.lines.iter().map(|line| line.id.clone()).collect();
        self.wgpu_state.keep_frozen(&left);
        Next::moving(moves)
    }

    fn draw_line(&mut self, id: ObjectId, look: Look) {
        let Some(drawn) = self.lines_drawn() else { return };
        let spawned = std::thread::Builder::new().name("spatil-frozen".into()).spawn(move || {
            let plate = draw(&look);
            let _ = drawn.send((id, look, plate));
        });
        if let Err(err) = spawned {
            tracing::warn!("no thread to say that an app doesn't answer: {err}");
        }
    }

    fn lines_drawn(&mut self) -> Option<Sender<(ObjectId, Look, Option<Plate>)>> {
        if self.frozen.drawn.is_none() {
            let (tx, rx) = channel::<(ObjectId, Look, Option<Plate>)>();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
                let Event::Msg((id, look, Some(plate))) = event else { return };
                state.wake("an app that doesn't answer");
                let Some(line) = state.frozen.lines.iter_mut().find(|line| line.id == id) else { return };
                // An older one may come after a newer one.
                if line.drawing.as_ref() == Some(&look) {
                    (line.size, line.buttons, line.shows) = (plate.size, plate.buttons, line.drawing.take());
                    state.wgpu_state.set_frozen_picture(&id, &plate.picture);
                }
            });
            if let Err(err) = inserted {
                tracing::warn!("nothing will say that an app doesn't answer: {err}");
                return None;
            }
            self.frozen.drawn = Some(tx);
        }
        self.frozen.drawn.clone()
    }

    /// The line at a point, and the button of it.
    fn line_under(&self, location: Point<f64, Logical>) -> Option<(Entity, Option<Choice>)> {
        if self.frozen.lines.is_empty() {
            return None;
        }
        let window = self.window_entity(raycast_entity(self, location)?.entity);
        let line = self.frozen.lines.iter().find(|line| line.window == window && line.shown > 0.5)?;
        if self.shows_its_back(window, location) {
            return None;
        }
        let (transform, size) = {
            let (transform, surface) = (self.world.get::<&Transform>(window).ok()?, self.world.get::<&WaylandSurface>(window).ok()?);
            (transform.world_matrix, surface.size)
        };
        let (at, ..) = plane_point(&transform, &cursor_ray(self, location)?, size)?;
        let (corner, k) = place([size.0 as f32, size.1 as f32], line.size, line.larger);
        let [x, y] = [(at.x as f32 - corner[0]) / k, (at.y as f32 - corner[1]) / k];
        let inside = |[left, top, w, h]: [f32; 4]| x >= left && x < left + w && y >= top && y < top + h;
        if !inside([0.0, 0.0, line.size[0], line.size[1]]) {
            return None;
        }
        let over = line.buttons.iter().position(|button| inside(*button)).map(|i| [Choice::Wait, Choice::Close][i]);
        Some((window, over))
    }

    /// Whether the pointer is on such a line, which lights its button.
    pub(crate) fn hover_frozen(&mut self, location: Point<f64, Logical>) -> bool {
        let under = self.line_under(location);
        let lit = under.and_then(|(window, choice)| Some((window, choice?)));
        if self.frozen.lit != lit {
            self.frozen.lit = lit;
            self.wake("an app that doesn't answer");
        }
        under.is_some()
    }

    pub(crate) fn press_frozen(&mut self, code: u32, left: bool, location: Point<f64, Logical>) -> bool {
        let Some((window, choice)) = self.line_under(location) else { return false };
        self.frozen.held.push(code);
        if left {
            self.frozen.pressed = choice.map(|choice| (window, choice));
            self.wake("a button on a frozen app's line");
        }
        true
    }

    /// A button went down on a line, so its release belongs there.
    pub(crate) fn release_frozen(&mut self, code: u32, state: ButtonState, left: bool) -> bool {
        let Some(at) = self.frozen.held.iter().position(|held| *held == code).filter(|_| state == ButtonState::Released) else { return false };
        self.frozen.held.swap_remove(at);
        self.wake("a button on a frozen app's line");
        if left
            && let Some((window, choice)) = self.frozen.pressed.take()
            && self.line_under(self.pointer_location) == Some((window, Some(choice)))
        {
            self.take_choice(window, choice);
        }
        true
    }

    pub(crate) fn on_frozen_line(&self, location: Point<f64, Logical>) -> bool {
        self.line_under(location).is_some()
    }

    /// What a key does to the buttons that have the keys. Shortcuts stay as they are.
    pub(crate) fn frozen_key(&self, mods: &ModifiersState, sym: Keysym) -> Option<FrozenKey> {
        self.frozen.keys?;
        if mods.ctrl || mods.alt || mods.logo || sym.is_modifier_key() {
            return None;
        }
        Some(match sym.raw() {
            keysyms::KEY_Tab | keysyms::KEY_ISO_Left_Tab | keysyms::KEY_Left | keysyms::KEY_Right | keysyms::KEY_Up | keysyms::KEY_Down => FrozenKey::Other,
            keysyms::KEY_Return | keysyms::KEY_KP_Enter | keysyms::KEY_space => FrozenKey::Take,
            keysyms::KEY_Escape => FrozenKey::Leave,
            _ => FrozenKey::Nothing,
        })
    }

    pub(crate) fn press_frozen_key(&mut self, key: FrozenKey) {
        let Some((window, choice)) = self.frozen.keys else { return };
        match key {
            FrozenKey::Other => self.frozen.keys = Some((window, if choice == Choice::Wait { Choice::Close } else { Choice::Wait })),
            FrozenKey::Take => self.take_choice(window, choice),
            FrozenKey::Leave => self.frozen.keys = None,
            FrozenKey::Nothing => {}
        }
    }

    fn take_choice(&mut self, window: Entity, choice: Choice) {
        self.frozen.keys = None;
        self.wake("an app that doesn't answer");
        let Some(surface) = self.world.get::<&WaylandSurface>(window).ok().map(|s| s.surface.clone()) else { return };
        let Some(client) = surface.client().map(|client| client.id()) else { return };
        // It may have answered under your finger.
        let Some(app) = self.frozen.apps.iter_mut().find(|app| app.client == client && app.asked.frozen) else { return };
        match choice {
            Choice::Wait => app.left_alone = true,
            Choice::Close => self.end_app(&surface, client),
        }
    }

    fn end_app(&mut self, surface: &WlSurface, client: ClientId) {
        if self.is_x11(surface) {
            return;
        }
        let pid = surface.client().and_then(|client| client.get_credentials(&self.display_handle).ok()).map(|who| who.pid);
        match pid.filter(|pid| *pid > 1 && *pid != std::process::id() as i32) {
            Some(pid) => match crate::children::end_process(pid) {
                Ok(()) => tracing::info!("ended process {pid}, which didn't answer"),
                Err(err) => tracing::warn!("process {pid} can't be ended: {err}"),
            },
            None => tracing::warn!("no process is known for an app that doesn't answer"),
        }
        // A child of it may still hold the connection, and with it the windows.
        self.display_handle.backend_handle().kill_client(client, DisconnectReason::ConnectionClosed);
    }

    /// For `scene_state`.
    pub(crate) fn frozen_report(&self) -> serde_json::Value {
        let line = |line: &Line| {
            let (number, size, matrix) = {
                let (surface, transform) = (self.world.get::<&WaylandSurface>(line.window).ok()?, self.world.get::<&Transform>(line.window).ok()?);
                (surface.window_id, [surface.size.0 as f32, surface.size.1 as f32], transform.world_matrix)
            };
            let window = Window::drawn(&matrix, size[0] as u32);
            let (corner, k) = place(size, line.size, line.larger);
            let on_screen = |[x, y, w, h]: [f32; 4]| {
                let (x, y) = (corner[0] + (x + w / 2.0) * k, corner[1] + (y + h / 2.0) * k);
                let point = window.centre + window.rotation * cgmath::Vector3::new(x - size[0] / 2.0, size[1] / 2.0 - y, 0.0) * window.pixel;
                self.outputs.iter().find_map(|slot| {
                    let clip = slot.camera.build_view_projection_matrix() * point.extend(1.0);
                    let (x, y, (w, h)) = (clip.x / clip.w, clip.y / clip.w, slot.size());
                    let at = [(x as f64 + 1.0) / 2.0 * w + slot.position.x as f64, (1.0 - y as f64) / 2.0 * h + slot.position.y as f64];
                    (clip.w > 0.0 && x.abs() <= 1.0 && y.abs() <= 1.0).then_some(at)
                })
            };
            let choice = |choice: Choice| format!("{choice:?}");
            Some(serde_json::json!({
                "window_id": number,
                "shown": line.shown,
                "says": line.shows.as_ref().map(|look| &look.app),
                "small": line.shows.as_ref().map(|look| &look.small),
                "keys_on": self.frozen.keys.filter(|(window, _)| *window == line.window).map(|(_, on)| choice(on)),
                "larger": k,
                "width": line.size[0] * k,
                "wait": on_screen(line.buttons[0]),
                "close": on_screen(line.buttons[1]),
            }))
        };
        serde_json::json!({
            "asked": self.frozen.apps.iter().filter(|app| !app.asked.frozen).count(),
            "silent": self.frozen.apps.iter().filter(|app| app.asked.frozen).count(),
            "left_alone": self.frozen.apps.iter().filter(|app| app.left_alone).count(),
            "lines": self.frozen.lines.iter().filter_map(line).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
#[path = "../tests/state/frozen.rs"]
mod tests;
