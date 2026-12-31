//! An app picked in the drawer: a panel has the glass until its window comes, and what you did comes back if it doesn't.

use std::time::Instant;

use hecs::Entity;
use smithay::reexports::calloop::channel::Sender;
use smithay::wayland::xdg_activation::XdgActivationToken;
use spatil_shell::drawer::{Shelf, icon_key};
use spatil_services::tray::TrayPixmap;
use spatil_world::body::{Place, Travel};
use spatil_world::landing::{self, Window};
use spatil_world::village::{Destination, Villages};

use crate::shell::launch::app_command;
use crate::handlers::foreign_toplevel_list::title_and_app_id;
use crate::scene::WORLD_SCALE;
use crate::scene::components::{PickedBy, SteppedOut, Unplaced, WaylandSurface};
use crate::redraw::Next;
use crate::state::SpatilState;
use crate::state::asked::Launched;
use crate::state::panels::{Flight, Panel};
use crate::state::picks::{Change, NoX11, Pick, Picks, taking};
use crate::state::window_back::Says;

#[derive(Default)]
pub struct Waiting {
    pub(super) picks: Picks<Entity>,
    pub(super) panels: Vec<Panel>,
    /// While you wait.
    pub(super) stood: Option<Stood>,
    pub(super) flight: Option<Flight>,
    pub(super) drawn: Option<Sender<(u32, Says, TrayPixmap)>>,
}

/// Where a new window opens for someone there: the middle of what they see, and the floors.
#[derive(Clone)]
pub(crate) struct Opened {
    place: Place,
    ahead: [f32; 2],
    floors: Vec<u8>,
}

pub(super) struct Stood {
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

/// A process that has ended, though its parent may not have looked yet.
fn has_ended(process: u32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{process}/stat")).unwrap_or_default();
    stat.rsplit_once(") ").is_none_or(|(_, rest)| rest.starts_with(['Z', 'X']))
}

impl SpatilState {
    /// An app picked in the drawer. `icon` is where it was on the screen, in the shell's pixels.
    pub(crate) fn open_app(&mut self, id: &str, shelf: Shelf, icon: Option<[f32; 4]>) {
        let Some(app) = self.apps.list.iter().find(|app| app.id == id).cloned() else { return };
        self.count_pick(id);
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

        let covered = self.hold_for(stand_in, &output) || self.waits_on_glass(&output);
        if let Some(raised) = self.fullscreen_on(&output) {
            self.step_out(raised);
        }
        self.clear_glass(&output);
        self.drop_focus();
        self.go_before_place(&from, stand_in, on, self.travel_under(covered, &output));
        let k = self.shell_divisor() as f32;
        let icon = icon.map(|rect| rect.map(|side| side * k));
        let growth = self.panel_growth(&output, icon, covered);
        self.add_panel(number, app, from, stand_in, &output, growth);
        let place = self.body_of(&output).place();
        self.waiting.stood = Some(Stood { output: output.clone(), place, before });
        if let Some(rect) = icon {
            self.fly_picked_icon(number, &icon_key(shelf, id), output, rect);
        }
    }

    /// Before anything moves for a pick. If you were waiting already, it is what you did before that.
    fn what_you_were_doing(&mut self, output: &str) -> Before {
        if let Some(stood) = self.waiting.stood.take().filter(|stood| stood.output == output) {
            return stood.before;
        }
        Before { place: self.body_of(output).place(), windows: self.glasses.shown(output), used: self.focused_entity() }
    }

    /// The villages with every place that is kept for a window to come.
    pub(super) fn kept_places(&mut self) -> Villages<Entity> {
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

    /// Where the panel for the place `stand_in` keeps stands in the world: as large as a focused window.
    pub(super) fn panel_at(&self, kept: &Villages<Entity>, layout: &spatil_world::layout::Layout, stand_in: Entity) -> Option<Window> {
        let area = self.glass_area(self.outputs.primary()?.name());
        let size = [area.w as f32 / WORLD_SCALE, area.h as f32 / WORLD_SCALE];
        Some(layout.window(&layout.home(kept, stand_in)?, size, 1.0 / WORLD_SCALE))
    }

    /// Takes you to where you will read the window that is to come, so that nothing has to move then.
    fn go_before_place(&mut self, from: &Opened, stand_in: Entity, on: usize, travel: Travel) {
        let (kept, layout, screens) = (self.kept_places(), self.layout(), self.screens());
        let Some(window) = self.panel_at(&kept, &layout, stand_in).filter(|_| on < screens.len()) else { return };
        let landing = landing::land(&window, &screens, on, self.wgpu_state.family());
        // One too low for this monitor is only on its glass.
        let pose = if landing.screen == on { landing.pose } else { from.place.pose };
        self.landed_on = self.outputs.get(on).map(|s| s.name().to_string());
        if let Some(body) = self.body_on(on) {
            body.go(Place { pose, window: None }, travel);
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
        self.end_pick(number, entity)
    }

    fn end_pick(&mut self, number: u32, window: Entity) -> Option<bool> {
        let pick = self.waiting.picks.end(number, Instant::now())?;
        self.let_panel_go(&pick);
        if let Some(panel) = self.waiting.panel(number) {
            panel.window = Some((window, 0.0));
        }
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
        match self.end_pick(number, entity) {
            Some(true) => self.bring_forward(entity),
            Some(false) => {}
            None => return false,
        }
        true
    }

    /// A window you left comes up in its panel, as a new one does.
    fn bring_forward(&mut self, entity: Entity) {
        let fullscreen = self.world.satisfies::<&SteppedOut>(entity).unwrap_or(false);
        self.open_up(entity);
        if fullscreen {
            self.go_fullscreen(entity, None);
        }
    }

    /// Its window went before it showed.
    pub(crate) fn picked_closed(&mut self, entity: Entity) {
        self.waiting.picks.forget_window(entity);
    }

    /// Escape: back to what you were doing. The app still opens, and waits in its place.
    pub(crate) fn stop_waiting(&mut self) {
        self.waiting.picks.leave();
        if let Some(stood) = self.waiting.stood.take() {
            self.go_back(stood);
        }
    }

    fn go_back(&mut self, stood: Stood) {
        if let Some(window) = self.last_used(&stood.before.windows) {
            self.panels_uncover(&stood.output);
            self.take_up_by(window, self.travel_under(true, &stood.output));
            return self.put_straight(&stood.before.windows);
        }
        self.panels_go_home();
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

    pub(crate) fn tick_waiting(&mut self) -> Next {
        if self.waiting.panels.is_empty() && self.waiting.stood.is_none() {
            return Next::Rest;
        }
        if !self.session_locked() {
            if self.waiting.stood.as_ref().is_some_and(|stood| self.went_elsewhere(stood)) {
                self.waiting.stood = None;
                self.waiting.picks.leave();
                self.panels_go_home();
            }
            if self.shell.drawer.is_open() {
                self.waiting.picks.leave();
            }
        }
        self.waiting.picks.end_turned_away(Instant::now(), has_ended);
        let changes = self.waiting.picks.tick(Instant::now());
        let changed = !changes.is_empty();
        for change in changes {
            match change {
                Change::Failed(number) if self.opened_unnoticed(number) => self.give_up(number),
                Change::Failed(_) => {}
                Change::Gone(number) => self.give_up(number),
            }
        }
        // Nothing comes up any more where you wait.
        let over = self.waiting.stood.as_ref().is_some_and(|stood| !self.still_waits_on_glass(&stood.output)) && self.may_be_moved();
        if let Some(stood) = self.waiting.stood.take_if(|_| over) {
            self.go_back(stood);
        }
        Next::moving(changed).or(Next::at(self.waiting.picks.next_change(Instant::now())))
    }

    /// A process asked for X11 and there is none. If it is one you wait for, its panel can say why nothing comes.
    pub(crate) fn turned_away_from_x11(&mut self, process: u32, why: NoX11) {
        if self.waiting.picks.list().is_empty() {
            return;
        }
        let family = crate::shell::privacy::lineage(std::path::Path::new("/proc"), process);
        let Some(number) = self.waiting.picks.answered_by(self.token_of_process(process), &family).map(|pick| pick.number) else { return };
        self.waiting.picks.turn_away(number, process, why);
        let program = match why {
            NoX11::Off => None,
            _ => Some(self.config.x11.program.clone()),
        };
        self.draw_why(number, Says::NeedsX11 { why, program });
    }

    /// The pick a process was started for, by the token it was given. It keeps that when its parents are gone.
    fn token_of_process(&self, process: u32) -> Option<u32> {
        let environ = std::fs::read(format!("/proc/{process}/environ")).ok()?;
        let token = environ.split(|byte| *byte == 0).find_map(|line| line.strip_prefix(b"XDG_ACTIVATION_TOKEN="))?;
        let token = XdgActivationToken::from(String::from_utf8(token.to_vec()).ok()?);
        self.xdg_activation_state.data_for_token(&token)?.user_data.get::<Launched>()?.pick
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
}
