//! An app picked in the drawer: you step back, and a panel stands where its window will, if it is slow.

use std::time::{Duration, Instant};

use cgmath::{EuclideanSpace, InnerSpace, Quaternion};
use hecs::Entity;
use smithay::reexports::calloop::channel::{Event, Sender, channel};
use spatil_familiar::drawer::{Shelf, icon_key};
use spatil_services::apps::App;
use spatil_services::tray::TrayPixmap;
use spatil_world::body::Place;
use spatil_world::landing::{self, Window};
use spatil_world::village::{Address, Destination, PLACES, Villages};

use crate::familiar::launch::app_command;
use crate::handlers::foreign_toplevel_list::title_and_app_id;
use crate::outputs::OutputSlot;
use crate::renderer::LABEL_ROOM;
use crate::scene::WORLD_SCALE;
use crate::scene::components::{PickedBy, Unplaced, WaylandSurface};
use crate::state::SpatilState;
use crate::state::picks::{Change, Pick, Picks, taking};
use crate::state::window_back::{WAITING_ICON, WAITING_SCALE, waiting_label};

/// How fast a panel comes and goes.
const FADE_MS: f32 = 160.0;
/// The icon is at its panel once the drawer has closed.
const FLIGHT_MS: f32 = 420.0;
/// How fast a panel moves to another place, per second.
const MOVES: f32 = 12.0;
/// The panel shows by then, however long the step back takes.
const SHOWS_BY: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub struct Waiting {
    picks: Picks<Entity>,
    panels: Vec<Panel>,
    /// While you stand back and wait.
    stood: Option<Stood>,
    flight: Option<Flight>,
    drawn: Option<Sender<(u32, bool, TrayPixmap)>>,
}

struct Panel {
    number: u32,
    app: App,
    /// Where you were when you picked it, to find it another place.
    from: Opened,
    shows: bool,
    /// Its window is there, or it has given up.
    ends: bool,
}

/// Where a new window opens for someone there: the middle of what they see, and the floors.
#[derive(Clone)]
struct Opened {
    place: Place,
    ahead: [f32; 2],
    floors: Vec<u8>,
}

struct Stood {
    output: String,
    /// Where you stand.
    place: Place,
    before: Before,
}

/// What you were doing.
#[derive(Clone)]
struct Before {
    place: Place,
    /// On the glass.
    windows: Vec<Entity>,
    used: Option<Entity>,
}

struct Flight {
    number: u32,
    from: [f32; 4],
    ms: f32,
}

fn drawn_at(window: &Window, up: f32) -> cgmath::Vector3<f32> {
    window.centre + window.up() * up
}

impl Waiting {
    /// You picked something and wait for it, with nothing else to type in.
    pub(crate) fn you_wait(&self) -> bool {
        self.stood.is_some()
    }

    /// What opens now may be something you have left: it doesn't get the keyboard before it is known.
    pub(crate) fn left_any(&self) -> bool {
        self.picks.left_any()
    }

    fn panel(&mut self, number: u32) -> Option<&mut Panel> {
        self.panels.iter_mut().find(|panel| panel.number == number)
    }
}

impl SpatilState {
    /// An app picked in the drawer. `icon` is where it was on the screen, in Familiar's pixels.
    pub(crate) fn open_app(&mut self, id: &str, shelf: Shelf, icon: Option<[f32; 4]>) {
        let Some(app) = self.apps.list.iter().find(|app| app.id == id).cloned() else { return };
        let number = self.waiting.picks.next_number();
        let started = app_command(&app).and_then(|cmd| self.start(cmd, Some(number)).map_err(|err| err.to_string()));
        if let Err(err) = &started {
            tracing::warn!("could not open {}: {err}", app.name);
        }
        self.sync_active_view();
        let output = self.glass_here();
        let Some(on) = self.outputs.index_of(&output) else { return };
        let before = self.what_you_were_doing(&output);
        let screens = self.screens();
        let floors = self.layout().floors_shown(&screens, on, before.place.pose.position.y);
        let from = Opened { place: before.place, ahead: screens[on].centre, floors };
        let kept = self.kept_places();
        let to = self.opening_among(&kept, &from.place, from.ahead, &from.floors);
        let stand_in = self.world.spawn(());
        self.waiting.picks.add(number, stand_in, to, started.ok(), Instant::now());
        self.waiting.panels.push(Panel { number, app: app.clone(), from, shows: false, ends: false });

        if let Some(raised) = self.fullscreen_on(&output) {
            self.step_out(raised);
        }
        self.clear_glass(&output);
        self.drop_focus();
        if let Some(window) = self.kept_window(stand_in) {
            self.wgpu_state.add_waiting(number, window);
            self.draw_waiting_labels(number, &app);
            self.step_back_from_place(stand_in, &window, on);
        }
        let place = self.body_of(&output).place();
        self.waiting.stood = Some(Stood { output: output.clone(), place, before });
        self.waiting.flight = None;
        if let Some([x, y, w, h]) = icon.filter(|_| self.config.animation.enabled) {
            let k = self.familiar_divisor() as f32;
            let from = [x * k, y * k, w * k, h * k];
            if self.wgpu_state.fly_icon(&icon_key(shelf, id), output, from) {
                self.waiting.flight = Some(Flight { number, from, ms: 0.0 });
            }
        }
    }

    /// Before anything moves for a pick. If you were waiting already, it is what you did before that.
    fn what_you_were_doing(&mut self, output: &str) -> Before {
        let arriving = self.arriving.take().is_some_and(|a| a.came_from_glass());
        if let Some(stood) = self.waiting.stood.take().filter(|stood| stood.output == output) {
            return stood.before;
        }
        let glass = self.glasses.get(output);
        let windows = match self.glasses.shown(output) {
            shown if shown.is_empty() && arriving => glass.map(|glass| glass.last()).unwrap_or_default(),
            shown => shown,
        };
        Before { place: self.body_of(output).place(), windows, used: self.focused_entity() }
    }

    /// The villages with every place that is kept for a window to come.
    fn kept_places(&mut self) -> Villages<Entity> {
        let mut picks = std::mem::take(&mut self.waiting.picks);
        let kept = picks.kept(&self.villages, |kept, number| {
            let from = self.waiting.panels.iter().find(|panel| panel.number == number).map(|panel| panel.from.clone());
            let from = from.unwrap_or(Opened { place: self.wgpu_state.body.place(), ahead: [0.0; 2], floors: vec![0, 1, 2] });
            self.opening_among(kept, &from.place, from.ahead, &from.floors)
        });
        self.waiting.picks = picks;
        kept
    }

    /// Where a new window goes that no pick is waiting for: beside the places kept, never in one.
    pub(crate) fn opening_beside_kept(&mut self, entity: Entity, place: &Place, ahead: [f32; 2], floors: &[u8]) -> Destination<Entity> {
        let mut kept = self.kept_places();
        let to = self.opening_among(&kept, place, ahead, floors);
        if self.waiting.picks.list().is_empty() || !kept.settle(entity, to) {
            return to;
        }
        taking(&kept, &self.villages, entity).unwrap_or(to)
    }

    /// The panel for the place `stand_in` keeps: as large as a focused window.
    fn kept_window(&mut self, stand_in: Entity) -> Option<Window> {
        let (kept, layout) = (self.kept_places(), self.layout());
        self.panel_at(&kept, &layout, stand_in)
    }

    fn panel_at(&self, kept: &Villages<Entity>, layout: &spatil_world::layout::Layout, stand_in: Entity) -> Option<Window> {
        let area = self.glass_area(self.outputs.primary()?.name());
        let size = [area.w as f32 / WORLD_SCALE, area.h as f32 / WORLD_SCALE];
        Some(layout.window(&layout.home(kept, stand_in)?, size, 1.0 / WORLD_SCALE))
    }

    /// Moves you until the whole floor round a kept place is in view.
    fn step_back_from_place(&mut self, stand_in: Entity, window: &Window, on: usize) {
        let (kept, layout) = (self.kept_places(), self.layout());
        let floor: Vec<Entity> = match kept.address_of(stand_in) {
            Some(at) => (0..PLACES).filter_map(|place| kept.at(Address { place, ..at })).collect(),
            None => vec![stand_in],
        };
        let there = |entity: Entity| match self.villages.has(entity) {
            true => self.landing_window(entity),
            false => self.panel_at(&kept, &layout, entity),
        };
        let windows: Vec<Window> = floor.iter().filter_map(|entity| there(*entity)).collect();
        let others: Vec<Window> = kept.everyone().into_iter().filter(|e| !floor.contains(e)).filter_map(there).collect();
        let screens = self.screens();
        let before: Vec<Window> = windows.iter().filter(|w| *w != window).chain(&others).copied().collect();
        let pose = self.body_of(self.outputs.get(on).map(OutputSlot::name).unwrap_or_default()).place().pose;
        let landing = match window.seen_whole(&pose, &screens[on], &before) {
            true => landing::Landing { pose, screen: on },
            false => match landing::step_back(&windows, &others, &screens, on, self.wgpu_state.family()) {
                Some(landing) => landing,
                None => return,
            },
        };
        let travel = self.travel();
        self.landed_on = self.outputs.get(landing.screen).map(|s| s.name().to_string());
        if let Some(body) = self.body_on(landing.screen) {
            body.go(Place { pose: landing.pose, window: None }, travel);
        }
    }

    /// The pick a new window belongs to, by its token or its process.
    fn pick_of(&self, entity: Entity) -> Option<u32> {
        if self.waiting.picks.list().is_empty() {
            return None;
        }
        if let Some(pick) = self.waiting.picks.of_window(entity) {
            return Some(pick.number);
        }
        let token = self.world.get::<&PickedBy>(entity).ok().map(|picked| picked.0);
        self.waiting.picks.answered_by(token, &self.family_of(entity)).map(|pick| pick.number)
    }

    /// Whether a window you picked comes up to you; None if it isn't one.
    pub(crate) fn picked_comes_up(&self, entity: Entity) -> Option<bool> {
        self.pick_of(entity).and_then(|number| self.waiting.picks.get(number)).map(|pick| pick.comes_up)
    }

    /// A window that has a size now and doesn't show yet takes the place kept for it. False if none is.
    pub(crate) fn take_kept_place(&mut self, entity: Entity) -> bool {
        let Some(number) = self.pick_of(entity).filter(|_| self.waiting.picks.of_window(entity).is_none()) else { return false };
        let kept = self.kept_places();
        let Some(Pick { stand_in, .. }) = self.waiting.picks.get(number).cloned() else { return false };
        let Some(to) = taking(&kept, &self.villages, stand_in) else { return false };
        if !self.settle_at(entity, to) {
            return false;
        }
        self.waiting.picks.has_window(number, entity);
        self.waiting.picks.stay_beside(&kept, &self.villages, stand_in, entity);
        true
    }

    /// The window shows: its panel goes. Whether it comes up to you, if you picked it.
    pub(crate) fn picked_shows(&mut self, entity: Entity) -> Option<bool> {
        let number = self.waiting.picks.of_window(entity)?.number;
        self.end_pick(number)
    }

    fn end_pick(&mut self, number: u32) -> Option<bool> {
        let pick = self.waiting.picks.end(number, Instant::now())?;
        self.let_panel_go(&pick);
        Some(pick.comes_up)
    }

    fn let_panel_go(&mut self, pick: &Pick<Entity>) {
        let _ = self.world.despawn(pick.stand_in);
        if let Some(panel) = self.waiting.panel(pick.number) {
            panel.ends = true;
        }
    }

    /// A window that shows already has the token of pick `number`: the app brought it forward
    /// instead of opening one. False if nothing was picked by that number lately.
    pub(crate) fn picked_came_forward(&mut self, entity: Entity, number: u32) -> bool {
        if self.waiting.picks.has_come(number) {
            return true;
        }
        match self.end_pick(number) {
            Some(true) => self.take_up(entity),
            Some(false) => {}
            None => return false,
        }
        true
    }

    /// Its window went before it showed.
    pub(crate) fn picked_closed(&mut self, entity: Entity) {
        self.waiting.picks.forget_window(entity);
    }

    /// Escape: back to what you were doing. The app still opens, and waits in its place.
    pub(crate) fn stop_waiting(&mut self) {
        self.waiting.picks.leave();
        self.stop_flight();
        if let Some(stood) = self.waiting.stood.take() {
            self.go_back(stood);
        }
    }

    fn go_back(&mut self, stood: Stood) {
        if let Some(window) = self.last_used(&stood.before.windows) {
            return self.take_up(window);
        }
        let travel = self.travel();
        if let Some(body) = self.outputs.index_of(&stood.output).and_then(|on| self.body_on(on)) {
            body.go(stood.before.place, travel);
        }
        if let Some(window) = stood.before.used.filter(|window| self.world.contains(*window)) {
            self.focus_entity(window);
        }
    }

    /// The world was laid out anew, and you with it.
    pub(crate) fn stand_there_again(&mut self) {
        let place = self.waiting.stood.as_ref().map(|stood| self.body_of(&stood.output).place());
        if let (Some(stood), Some(place)) = (self.waiting.stood.as_mut(), place) {
            stood.place = place;
        }
    }

    /// Between what you did and what you picked, on `output`.
    pub(crate) fn waits_from_glass(&self, output: &str) -> bool {
        self.waiting.stood.as_ref().is_some_and(|stood| stood.output == output && !stood.before.windows.is_empty())
    }

    /// You did something else than wait.
    fn went_elsewhere(&self, stood: &Stood) -> bool {
        // A window that doesn't show yet may have the keyboard already.
        let typing = self.focused_entity().is_some_and(|window| !self.world.satisfies::<&Unplaced>(window).unwrap_or(false));
        let there = self.outputs.by_name(&stood.output).map(|slot| self.body_of(slot.name()).place());
        typing
            || self.travel.going()
            || self.handling_a_window()
            || there.is_none_or(|place| place.window != stood.place.window || !place.pose.close_to(&stood.place.pose))
    }

    pub(crate) fn tick_waiting(&mut self, dt_ms: f32) {
        if self.waiting.panels.is_empty() && self.waiting.stood.is_none() {
            return;
        }
        if !self.session_locked() {
            if self.waiting.stood.as_ref().is_some_and(|stood| self.went_elsewhere(stood)) {
                self.waiting.stood = None;
                self.waiting.picks.leave();
            }
            if self.familiar.drawer.is_open() {
                self.waiting.picks.leave();
            }
        }
        for change in self.waiting.picks.tick(Instant::now()) {
            match change {
                Change::Failed(number) if self.opened_unnoticed(number) => self.give_up(number),
                Change::Failed(_) => {}
                Change::Gone(number) => {
                    self.give_up(number);
                    let nothing_left = self.waiting.picks.list().is_empty() && self.may_be_moved();
                    if let Some(stood) = self.waiting.stood.take_if(|_| nothing_left) {
                        self.go_back(stood);
                    }
                }
            }
        }
        self.tick_panels(dt_ms);
    }

    fn give_up(&mut self, number: u32) {
        if let Some(pick) = self.waiting.picks.dismiss(number) {
            self.let_panel_go(&pick);
        }
    }

    /// The app has opened a window since, though nothing said that it was this one.
    fn opened_unnoticed(&self, number: u32) -> bool {
        let (Some(pick), Some(panel)) = (self.waiting.picks.get(number), self.waiting.panels.iter().find(|p| p.number == number)) else {
            return false;
        };
        let since = |surface: &WaylandSurface| surface.committed_at.is_some_and(|at| at >= pick.since);
        self.world.query::<&WaylandSurface>().iter().any(|(_, s)| since(s) && panel.app.is_called(&title_and_app_id(&s.surface).1))
    }

    fn tick_panels(&mut self, dt_ms: f32) {
        let (kept, layout) = (self.kept_places(), self.layout());
        let still = self.waiting.stood.as_ref().is_none_or(|stood| !self.body_of(&stood.output).moving());
        let step = if self.config.animation.enabled { dt_ms / FADE_MS } else { 1.0 };
        let near = 1.0 - (-MOVES * dt_ms / 1000.0).exp();
        let places: Vec<(u32, Option<Window>)> = self
            .waiting
            .picks
            .list()
            .iter()
            .map(|pick| (pick.number, self.panel_at(&kept, &layout, pick.stand_in).filter(|_| pick.window.is_none())))
            .collect();
        for panel in &mut self.waiting.panels {
            let Some(drawn) = self.wgpu_state.waiting.iter_mut().find(|drawn| drawn.number == panel.number) else {
                panel.ends = true;
                continue;
            };
            let pick = self.waiting.picks.get(panel.number);
            if let Some(pick) = pick {
                panel.shows |= pick.window.is_none() && (still || pick.since.elapsed() >= SHOWS_BY);
                drawn.failed = pick.failed.is_some();
            }
            if let Some((_, Some(to))) = places.iter().find(|(number, _)| *number == panel.number) {
                let share = if panel.shows && drawn.shown > 0.0 { near } else { 1.0 };
                let turned: Quaternion<f32> = drawn.window.rotation.nlerp(to.rotation, share);
                drawn.window = Window { centre: drawn.window.centre + (to.centre - drawn.window.centre) * share, rotation: turned, ..*to };
            }
            let ready = panel.shows && !panel.ends && drawn.label_size().is_some();
            drawn.shown = (drawn.shown + if ready { step } else if panel.ends { -step } else { 0.0 }).clamp(0.0, 1.0);
        }
        let gone = |number: u32| self.waiting.panels.iter().any(|p| p.number == number && p.ends);
        self.wgpu_state.waiting.retain(|drawn| !gone(drawn.number) || drawn.shown > 0.0);
        let left: Vec<u32> = self.wgpu_state.waiting.iter().map(|drawn| drawn.number).collect();
        self.waiting.panels.retain(|panel| left.contains(&panel.number));
    }

    fn stop_flight(&mut self) {
        if let Some(flight) = self.waiting.flight.as_mut() {
            flight.number = 0;
        }
    }

    /// Every frame, once the cameras are set: the picked icon goes from its cell to its panel, and
    /// is gone when that shows.
    pub(crate) fn tick_picked_icon(&mut self, dt_ms: f32) {
        let Some(mut flight) = self.waiting.flight.take() else { return };
        flight.ms += dt_ms;
        let output = self.wgpu_state.flying_icon.as_ref().map(|icon| icon.output.clone()).unwrap_or_default();
        let panel = self.wgpu_state.waiting.iter().find(|panel| panel.number == flight.number);
        let waits = self.waiting.picks.get(flight.number).is_some_and(|pick| pick.window.is_none()) && !self.session_locked();
        let to = panel.and_then(|panel| self.icon_on_screen(&output, &panel.window, panel.label_size()));
        let shown = panel.map_or(1.0, |panel| panel.shown);
        let Some(icon) = self.wgpu_state.flying_icon.as_mut() else { return };
        if let Some(to) = to {
            let t = (flight.ms / FLIGHT_MS).min(1.0);
            let eased = t * t * (3.0 - 2.0 * t);
            icon.rect = std::array::from_fn(|i| flight.from[i] + (to[i] - flight.from[i]) * eased);
        }
        // Its panel is drawn over the same spot, or its window is there first.
        icon.alpha = if waits && to.is_some() { 1.0 - shown } else { (icon.alpha - dt_ms / FADE_MS).max(0.0) };
        if icon.alpha > 0.0 {
            self.waiting.flight = Some(flight);
        } else {
            self.wgpu_state.flying_icon = None;
        }
    }

    /// Where the icon on a panel shows, in the output's logical pixels.
    fn icon_on_screen(&self, output: &str, window: &Window, label: Option<[u32; 2]>) -> Option<[f32; 4]> {
        let slot = self.outputs.by_name(output)?;
        let on_window = |px: f32| px / WAITING_SCALE * window.pixel;
        // As tall as an icon and its line of text until it is drawn.
        let [width, height] = label.map_or([WAITING_ICON as f32, WAITING_ICON as f32 * 1.4], |size| size.map(|px| px as f32));
        let fit = (window.size[0] * LABEL_ROOM / on_window(width)).min(window.size[1] * LABEL_ROOM / on_window(height)).min(1.0);
        let edge = on_window(WAITING_ICON as f32) * fit;
        let centre = drawn_at(window, on_window(height) * fit / 2.0 - edge / 2.0);
        let ahead = slot.camera.forward().normalize();
        let depth = (centre - slot.camera.eye.to_vec()).dot(ahead);
        if depth <= 0.01 {
            return None;
        }
        let clip = slot.camera.build_view_projection_matrix() * centre.extend(1.0);
        let (w, h) = slot.size();
        let at = [(clip.x / clip.w + 1.0) / 2.0 * w as f32, (1.0 - clip.y / clip.w) / 2.0 * h as f32];
        let size = edge / (depth * slot.screen().pixel);
        Some([at[0] - size / 2.0, at[1] - size / 2.0, size, size])
    }

    fn draw_waiting_labels(&mut self, number: u32, app: &App) {
        let Some(drawn) = self.waiting_labels_drawn() else { return };
        let (name, font) = (app.name.clone(), self.config.shell.font.clone());
        let icon = app.icon.clone().unwrap_or_default();
        let spawned = std::thread::Builder::new().name("spatil-waiting".into()).spawn(move || {
            for opened in [true, false] {
                let _ = drawn.send((number, !opened, waiting_label(&name, &icon, opened, &font)));
            }
        });
        if let Err(err) = spawned {
            tracing::warn!("no thread to draw a waiting panel: {err}");
        }
    }

    fn waiting_labels_drawn(&mut self) -> Option<Sender<(u32, bool, TrayPixmap)>> {
        if self.waiting.drawn.is_none() {
            let (tx, rx) = channel();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
                if let Event::Msg((number, failed, label)) = event {
                    state.wgpu_state.set_waiting_label(number, failed, &label);
                }
            });
            if let Err(err) = inserted {
                tracing::warn!("no waiting panels: {err}");
                return None;
            }
            self.waiting.drawn = Some(tx);
        }
        self.waiting.drawn.clone()
    }

    /// For `scene_state`.
    pub(crate) fn waiting_report(&self) -> serde_json::Value {
        let panel = |panel: &Panel| {
            let pick = self.waiting.picks.get(panel.number);
            let drawn = self.wgpu_state.waiting.iter().find(|drawn| drawn.number == panel.number)?;
            let seen_by = |slot: &&OutputSlot| {
                let to_screen = slot.camera.build_view_projection_matrix() * drawn.model();
                [[-0.5, -0.5], [0.5, -0.5], [-0.5, 0.5], [0.5, 0.5]].iter().all(|[x, y]| {
                    let corner = to_screen * cgmath::Vector4::new(*x, *y, 0.0, 1.0);
                    corner.w > 0.0 && (corner.x / corner.w).abs() <= 1.01 && (corner.y / corner.w).abs() <= 1.01
                })
            };
            Some(serde_json::json!({
                "app": panel.app.id,
                "shown": drawn.shown,
                "failed": drawn.failed,
                "ends": panel.ends,
                "comes_up": pick.is_some_and(|pick| pick.comes_up),
                "at": [drawn.window.centre.x, drawn.window.centre.y, drawn.window.centre.z],
                "size": drawn.window.size,
                "whole_on": self.outputs.iter().filter(seen_by).map(|slot| slot.name().to_string()).collect::<Vec<_>>(),
            }))
        };
        serde_json::json!({
            "panels": self.waiting.panels.iter().filter_map(panel).collect::<Vec<_>>(),
            "you_wait": self.waiting.you_wait(),
            "icon": self.wgpu_state.flying_icon.as_ref().map(|icon| serde_json::json!({ "output": icon.output, "rect": icon.rect, "alpha": icon.alpha })),
        })
    }
}
