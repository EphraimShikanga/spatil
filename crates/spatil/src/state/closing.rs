//! Shutting down, restarting and logging out: every app is asked to close first, and nothing is decided without you.

use std::time::{Duration, Instant};

use hecs::Entity;
use smithay::backend::input::ButtonState;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
use spatil_config::LidClose;
use spatil_services::logind::{self, Hold, LogindRequest};
use spatil_services::sanitize::sanitize;
use spatil_shell::closing::{AppIs, ClosingApp, ClosingDid, end_takes};
use spatil_shell::password::PasswordKey;
use spatil_world::landing;

use crate::input::raycast::raycast_entity;
use crate::redraw::Next;
use crate::scene::components::{Popup, Presentation, WaylandSurface};
use crate::shell::sample::SessionAction;
use crate::shell::session::{SessionCommand, action};
use crate::state::SpatilState;
use crate::state::jobs::step_to;

/// An app whose window is still there this long after it was asked is called still open.
const PATIENCE: Duration = Duration::from_secs(3);
/// An app that opens a window again after its last one has time anew so often.
const RETURNS: u8 = 2;
/// How often to ask who else holds it back, while somebody does.
const ASK_AGAIN: Duration = Duration::from_secs(2);
/// logind has this long to say who that is; a shutdown must not hang on the question.
const LOGIND_ANSWERS: Duration = Duration::from_secs(2);
/// With everything said and done the computer should be off long before this. If it isn't, the lights come back.
const NOTHING_HAPPENED: Duration = Duration::from_secs(30);
/// After a rehearsal the lights come back.
const REHEARSED: Duration = Duration::from_millis(800);
/// Between two looks when nothing says that something changed.
const LOOKS: Duration = Duration::from_secs(1);
/// One frame, so that what was asked for shows before the computer is told.
const A_FRAME: Duration = Duration::from_millis(50);
/// Round what stays the world gets at least this dark.
const DARKEST: f32 = 0.55;
const DARKENS_MS: f32 = 300.0;

/// Whose window it is. Every X11 window belongs to one client, so those go by their app's process.
#[derive(Debug, Clone, PartialEq)]
enum Owner {
    Client(ClientId),
    X11(u32),
    /// An X11 window nobody knows the app of.
    Window(ObjectId),
}

struct App {
    owner: Owner,
    name: String,
    /// The window that was asked last, by its number. The next one is asked when it is gone.
    asked: Option<u32>,
    windows: usize,
    fewest: usize,
    /// It was asked, or a window of it went.
    since: Instant,
    /// How often it had closed all of them and opened another.
    returns: u8,
    is: AppIs,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// Apps are asked, a recording is finished, or somebody else holds it back.
    Waits,
    /// logind was asked to do it whoever holds it back. It may ask for a password.
    Insists,
    Ends { until: Instant },
    /// The computer was told.
    Told { at: Instant },
}

pub(crate) struct Closing {
    how: SessionAction,
    stage: Stage,
    apps: Vec<App>,
    /// You said so: what is still open doesn't count any more.
    anyway: bool,
    saving: bool,
    /// Who else holds it back; None until logind has said.
    holds: Option<Vec<Hold>>,
    asked_logind: Option<Instant>,
    /// You were brought before the one that stays.
    shown: bool,
    /// What the card says.
    said: Option<spatil_shell::closing::Closing>,
}

#[derive(Default)]
pub struct ClosingHost {
    now: Option<Closing>,
    /// Buttons that went down on the card, or on nothing.
    buttons: Vec<u32>,
    ticks: bool,
    dim: f32,
}

/// One app's windows, the newest last.
struct Windows {
    owner: Owner,
    all: Vec<(u32, Entity, WlSurface)>,
}

impl App {
    /// The window to ask now, among those of `numbers` that are there, the newest last.
    fn next(&mut self, numbers: &[u32], now: Instant) -> Option<u32> {
        // Less than ever before is a step forward. One that opens new windows as the old ones close isn't.
        if numbers.len() < self.fewest {
            self.fewest = numbers.len();
            if self.returns < RETURNS {
                self.since = now;
            }
        }
        self.windows = numbers.len();
        if self.asked.is_some_and(|asked| numbers.contains(&asked)) {
            return None;
        }
        self.asked = numbers.last().copied();
        self.asked
    }

    /// Somebody may have opened it again. One that does so by itself, over and over, is still open.
    fn comes_back(&mut self, windows: usize, now: Instant) {
        if self.returns < RETURNS {
            self.since = now;
        }
        (self.fewest, self.asked, self.returns) = (windows, None, self.returns.saturating_add(1));
    }

    fn look(&mut self, frozen: bool, now: Instant) {
        self.is = match self.windows {
            0 => AppIs::Closed,
            _ if frozen => AppIs::Frozen,
            _ if now >= self.since + PATIENCE => AppIs::Stays,
            _ => AppIs::Asked,
        };
    }

    fn stays(&self) -> bool {
        matches!(self.is, AppIs::Stays | AppIs::Frozen)
    }
}

impl Closing {
    fn new(how: SessionAction) -> Self {
        Self { how, stage: Stage::Waits, apps: Vec::new(), anyway: false, saving: false, holds: None, asked_logind: None, shown: false, said: None }
    }

    fn all_closed(&self) -> bool {
        self.apps.iter().all(|app| app.is == AppIs::Closed)
    }

    /// When something changes here by itself.
    fn due(&self, now: Instant) -> Instant {
        let patience = self.apps.iter().filter(|app| app.is == AppIs::Asked).map(|app| app.since + PATIENCE);
        let logind = self.asked_logind.map(|at| at + if self.holds.is_some() { ASK_AGAIN } else { LOGIND_ANSWERS });
        let stage = match self.stage {
            Stage::Ends { until } => Some(until),
            _ => None,
        };
        patience.chain(logind).chain(stage).filter(|at| *at > now).fold(now + LOOKS, Instant::min)
    }

    fn told(&self) -> spatil_shell::closing::Closing {
        let holds = self.holds.iter().flatten().map(|hold| (hold.who.clone(), hold.why.clone())).collect();
        let apps = self.apps.iter().map(|app| ClosingApp { name: app.name.clone(), is: app.is }).collect();
        spatil_shell::closing::Closing { how: self.how, apps, holds, saves: self.saving }
    }
}

impl SpatilState {
    /// Your yes to logging out, restarting or shutting down.
    pub(crate) fn start_closing(&mut self, how: SessionAction) {
        if self.session_locked() || self.locker_starts() {
            return tracing::warn!("{} has to wait: the screen is locked, and nobody could answer an app", how.label());
        }
        match &mut self.closing.now {
            Some(now) if matches!(now.stage, Stage::Told { .. }) => self.closing.now = None,
            Some(now) => {
                if now.stage == Stage::Waits {
                    now.how = how;
                }
                return self.look_at_closing();
            }
            None => {}
        }
        tracing::info!("{}: every app is asked to close", how.label());
        self.closing.now = Some(Closing::new(how));
        self.sync_lid_inhibitor();
        self.finish_renaming(false);
        self.shell.hide_hint();
        if !self.config.reduced_motion() {
            self.step_back_from_all();
        }
        self.look_at_closing();
        self.keep_looking();
        self.point_if_still();
    }

    /// Nothing is on a window any more, and you see all of the workspace you're in.
    fn step_back_from_all(&mut self) {
        self.sync_active_view();
        let (used, here) = (self.focused_entity(), self.glass_here());
        let raised: Vec<Entity> = self.world.query::<&Presentation>().iter().map(|(entity, _)| entity).collect();
        for window in raised {
            self.return_to_ambient(window);
        }
        for name in self.outputs.iter().map(|slot| slot.name().to_string()).collect::<Vec<_>>() {
            self.clear_glass(&name);
        }
        let window = used.filter(|window| self.villages.has(*window)).or_else(|| self.window_order().into_iter().find(|window| self.villages.has(*window)));
        let (Some(window), Some(on)) = (window, self.outputs.index_of(&here)) else { return };
        let Some(at) = self.villages.address_of(window) else { return self.step_back_from(window, on) };
        let all = self.villages.in_village(at.village);
        let windows: Vec<_> = all.iter().filter_map(|window| self.landing_window(*window)).collect();
        let landing = landing::step_back(&windows, &self.standing_but(&all), &self.screens(), on, self.wgpu_state.family());
        if let (Some(landing), Some(at)) = (landing, self.landing_window(window)) {
            self.go_and_land(window, landing, &at, self.travel());
        }
    }

    pub(crate) fn is_closing(&self) -> bool {
        self.closing.now.is_some()
    }

    /// Stopped. What is closed stays closed.
    pub(crate) fn stop_closing(&mut self) {
        if self.closing.now.take().is_none() {
            return;
        }
        self.shell_do(|f| f.close_closing());
        self.sync_lid_inhibitor();
        self.point_if_still();
        self.wake("shutting down");
    }

    /// A clock for what happens by itself, also while nothing is drawn.
    fn keep_looking(&mut self) {
        if std::mem::replace(&mut self.closing.ticks, true) {
            return;
        }
        let inserted = self.loop_handle.insert_source(Timer::from_duration(Duration::from_millis(20)), |_, _, state: &mut SpatilState| {
            state.look_at_closing();
            match &state.closing.now {
                Some(now) => TimeoutAction::ToInstant(now.due(Instant::now())),
                None => {
                    state.closing.ticks = false;
                    TimeoutAction::Drop
                }
            }
        });
        if let Err(err) = inserted {
            tracing::warn!("shutting down: no clock: {err}");
            self.closing.ticks = false;
        }
    }

    fn owner_of(&self, surface: &WlSurface) -> Option<Owner> {
        match self.is_x11(surface) {
            true => Some(self.x11_process(surface).map_or_else(|| Owner::Window(surface.id()), Owner::X11)),
            false => Some(Owner::Client(surface.client()?.id())),
        }
    }

    fn open_windows(&self) -> Vec<Windows> {
        let mut windows: Vec<_> = {
            let mut query = self.world.query::<&WaylandSurface>().without::<&Popup>();
            let there = query.iter().filter(|(_, s)| s.visible && !s.closing && self.toplevels.iter().any(|t| *t.wl_surface() == s.surface));
            there.map(|(entity, s)| (s.window_id, entity, s.surface.clone())).collect()
        };
        windows.sort_by_key(|(number, ..)| *number);
        let mut out: Vec<Windows> = Vec::new();
        for window in windows {
            let Some(owner) = self.owner_of(&window.2) else { continue };
            match out.iter_mut().find(|app| app.owner == owner) {
                Some(app) => app.all.push(window),
                None => out.push(Windows { owner, all: vec![window] }),
            }
        }
        out
    }

    /// Goes as far as it can: asks who can be asked, and tells the computer once nothing stands in the way.
    pub(crate) fn look_at_closing(&mut self) {
        let Some(mut closing) = self.closing.now.take() else { return };
        if self.session_locked() || self.locker_starts() {
            tracing::info!("the screen is being locked: {} stops", closing.how.label());
            self.closing.now = Some(closing);
            return self.stop_closing();
        }
        let (now, was) = (Instant::now(), closing.stage);
        match closing.stage {
            Stage::Waits => self.wait_for_apps(&mut closing, now),
            Stage::Insists => {}
            Stage::Ends { .. } if !closing.anyway && !self.open_windows().is_empty() => {
                closing.stage = Stage::Waits;
                self.shell_do(|f| f.close_closing());
                self.wait_for_apps(&mut closing, now);
            }
            Stage::Ends { until } if now >= until => {
                closing.stage = Stage::Told { at: now };
                self.tell_the_computer(&closing, false);
            }
            Stage::Ends { .. } => {}
            Stage::Told { at } => {
                let rehearsal = self.logind.dry_run.dry_run;
                if now >= at + if rehearsal { REHEARSED } else { NOTHING_HAPPENED } {
                    self.closing.now = Some(closing);
                    self.stop_closing();
                    if rehearsal {
                        self.shell.show_hint("Only a rehearsal: the computer wasn't told");
                    }
                    return;
                }
            }
        }
        let (waits, stays) = (matches!(closing.stage, Stage::Waits | Stage::Insists), closing.apps.iter().any(App::stays));
        let told = closing.told();
        let news = closing.stage != was || closing.said.as_ref() != Some(&told);
        if waits && news {
            closing.said = Some(told.clone());
            self.shell_do(|f| f.show_closing(told));
        }
        let held = closing.holds.as_ref().is_some_and(|holds| !holds.is_empty());
        let asks_you = closing.stage == Stage::Waits && (stays || held);
        self.closing.now = Some(closing);
        if asks_you && self.lid_closed && !self.outputs.docked() && self.lid_close_mode() != LidClose::Ignore {
            self.lid_ends_closing();
        }
        if news {
            self.wake("shutting down");
        }
    }

    fn wait_for_apps(&mut self, closing: &mut Closing, now: Instant) {
        let there = self.open_windows();
        for windows in &there {
            if !closing.apps.iter().any(|app| app.owner == windows.owner) {
                let name = sanitize(&self.name_of_app(windows.all[0].1));
                let name = if name.is_empty() { "An app".to_string() } else { name };
                closing.apps.push(App { owner: windows.owner.clone(), name, asked: None, windows: 0, fewest: windows.all.len(), since: now, returns: 0, is: AppIs::Asked });
            }
        }
        for app in &mut closing.apps {
            let windows = there.iter().find(|windows| windows.owner == app.owner).map_or(&[][..], |windows| &windows.all);
            if app.is == AppIs::Closed && !windows.is_empty() {
                app.comes_back(windows.len(), now);
            }
            let numbers: Vec<u32> = windows.iter().map(|(number, ..)| *number).collect();
            let asks = app.next(&numbers, now).filter(|_| !closing.anyway);
            let window = windows.iter().find(|(number, ..)| Some(*number) == asks);
            if let Some(toplevel) = window.and_then(|(.., surface)| self.toplevels.iter().find(|t| t.wl_surface() == surface).cloned()) {
                self.ask_to_close(&toplevel);
            }
            let frozen = matches!(&app.owner, Owner::Client(client) if self.is_frozen(client));
            app.look(frozen, now);
        }
        if !closing.anyway && !closing.all_closed() {
            (closing.holds, closing.asked_logind) = (None, None);
            if !closing.shown && closing.apps.iter().any(App::stays) {
                closing.shown = true;
                self.show_what_stays(closing);
            }
            return;
        }
        closing.saving = self.recording();
        if closing.saving {
            return self.stop_recording();
        }
        if closing.how != SessionAction::LogOut && !self.nobody_holds_it(closing, now) {
            return;
        }
        let at_once = self.config.reduced_motion() || !self.config.animation.enabled;
        let takes = if at_once { A_FRAME } else { Duration::from_millis(end_takes(closing.how) as u64) };
        closing.stage = Stage::Ends { until: now + takes };
        self.shell_do(|f| f.end_closing(at_once));
    }

    /// Asks logind who else holds it back, and again while somebody does.
    fn nobody_holds_it(&mut self, closing: &mut Closing, now: Instant) -> bool {
        if self.logind.requests.is_none() {
            return true;
        }
        match (&closing.holds, closing.asked_logind) {
            (Some(holds), _) if holds.is_empty() => return true,
            (None, Some(at)) if now >= at + LOGIND_ANSWERS => {
                tracing::warn!("logind doesn't say who holds the shutdown back; going on");
                return true;
            }
            (Some(_), Some(at)) if now >= at + ASK_AGAIN => {}
            (_, None) => {}
            _ => return false,
        }
        closing.asked_logind = Some(now);
        self.logind_send(LogindRequest::Holds);
        false
    }

    pub(crate) fn logind_says_who_holds_it(&mut self, holds: Vec<Hold>) {
        let named = |hold: Hold| Hold { who: capitalized(&hold.who), why: hold.why };
        if let Some(closing) = self.closing.now.as_mut().filter(|closing| closing.stage == Stage::Waits && closing.asked_logind.is_some()) {
            closing.holds = Some(holds.into_iter().map(named).collect());
            self.look_at_closing();
        }
    }

    /// The one that stays has to be in sight: what it asks is answered there.
    fn show_what_stays(&mut self, closing: &Closing) {
        let stays: Vec<Entity> = closing.apps.iter().filter(|app| app.stays()).filter_map(|app| self.window_asked(app)).collect();
        let Some(first) = stays.first().copied() else { return };
        if self.config.reduced_motion() || self.shell.closing.lent() || stays.iter().any(|window| self.shows_whole(*window)) {
            return;
        }
        let root = self.family_root(first);
        if let Some(on) = self.outputs.index_of(&self.glass_here()).filter(|_| self.villages.has(root)) {
            self.step_back_from(root, on);
        }
    }

    fn window_asked(&self, app: &App) -> Option<Entity> {
        self.world.query::<&WaylandSurface>().iter().find(|(_, s)| Some(s.window_id) == app.asked && !s.closing).map(|(entity, _)| entity)
    }

    fn tell_the_computer(&mut self, closing: &Closing, anyway: bool) {
        let Some(action) = action(SessionCommand::Row(closing.how)) else { return };
        if self.logind.dry_run.intercept(action) {
            return;
        }
        if self.logind.requests.is_none() {
            self.closing_failed(logind::failure_note(action, None));
            return;
        }
        self.logind_send(if anyway { LogindRequest::PerformAnyway(action) } else { LogindRequest::Perform(action) });
    }

    /// logind said no. True if that was about this.
    pub(crate) fn closing_failed(&mut self, note: String) -> bool {
        // It may be held by the look that is under way.
        let out = self.closing.now.is_some() || self.shell.closing.out();
        if out {
            self.loop_handle.insert_idle(move |state| {
                state.stop_closing();
                state.shell.show_hint(&note);
            });
        }
        out
    }

    /// logind said yes: after a password, the end comes only now.
    pub(crate) fn closing_done(&mut self) {
        if let Some(closing) = self.closing.now.as_mut().filter(|closing| closing.stage == Stage::Insists) {
            closing.stage = Stage::Told { at: Instant::now() };
            self.shell_do(|f| f.end_closing(false));
        }
    }

    fn closing_did(&mut self, did: Option<ClosingDid>) {
        let (Some(did), Some(closing)) = (did, self.closing.now.as_mut()) else { return };
        match did {
            ClosingDid::Cancel => {
                tracing::info!("{}: cancelled", closing.how.label());
                self.stop_closing();
            }
            ClosingDid::Anyway if closing.holds.as_ref().is_some_and(|holds| !holds.is_empty()) => {
                closing.stage = Stage::Insists;
                closing.holds = None;
                let Some(closing) = self.closing.now.take() else { return };
                self.tell_the_computer(&closing, true);
                let rehearsal = self.logind.dry_run.dry_run;
                self.closing.now = Some(closing);
                if rehearsal {
                    self.closing_done();
                }
                self.look_at_closing();
            }
            ClosingDid::Anyway => {
                closing.anyway = true;
                self.look_at_closing();
            }
            ClosingDid::Go => {
                let stays = closing.apps.iter().position(App::stays);
                let window = stays.and_then(|at| self.closing.now.as_ref().and_then(|closing| self.window_asked(&closing.apps[at])));
                self.stop_closing();
                if let Some(window) = window {
                    self.go_to_window(window);
                }
            }
        }
    }

    /// The lid is shut while the computer waits for you: you have left, and what the lid does is done instead.
    fn lid_ends_closing(&mut self) {
        tracing::info!("the lid is closed and something is still open: not shutting down");
        self.stop_closing();
        match self.lid_close_mode() {
            LidClose::Suspend => self.session_command(SessionCommand::Sleep),
            _ => self.lid_closed_acts(),
        }
    }

    /// Every frame: how dark the world is round what stays.
    pub(crate) fn tick_closing_host(&mut self, dt_ms: f32) -> Next {
        self.look_at_closing();
        let listed = self.config.reduced_motion();
        let (mut lit, mut to) = (Vec::new(), 0.0);
        if let Some(closing) = self.closing.now.as_ref() {
            let stays: Vec<&App> = closing.apps.iter().filter(|app| app.stays()).collect();
            let waits = closing.stage == Stage::Waits;
            if waits && !stays.is_empty() {
                let windows = self.open_windows().into_iter().filter(|windows| stays.iter().any(|app| app.owner == windows.owner));
                lit = windows.flat_map(|windows| windows.all.into_iter().map(|(.., surface)| surface.id())).collect();
            }
            let held = closing.all_closed() && !closing.apps.is_empty() || closing.holds.as_ref().is_some_and(|holds| !holds.is_empty());
            if !waits || listed || held || !stays.is_empty() {
                to = self.config.shell.drawer_dim.max(DARKEST);
            }
        }
        let step = if self.config.animation.enabled { dt_ms / DARKENS_MS } else { 1.0 };
        let moves = step_to(&mut self.closing.dim, to, step);
        let farewell = &mut self.wgpu_state.farewell;
        // What was lit stays so while it gets light again.
        if !lit.is_empty() || self.closing.dim <= 0.0 {
            farewell.lit = lit;
        }
        (farewell.dim, farewell.dark) = (self.closing.dim, self.shell.closing.dark());
        Next::moving(moves)
    }

    /// A key for the card.
    pub(crate) fn closing_keysym(&mut self, sym: Keysym, mods: ModifiersState) {
        if sym.raw() == keysyms::KEY_XF86PowerOff {
            return self.shell_do(|f| f.closing_lends_keys(false));
        }
        let key = match sym.raw() {
            keysyms::KEY_Escape => PasswordKey::Escape,
            keysyms::KEY_Return | keysyms::KEY_KP_Enter => PasswordKey::Enter,
            keysyms::KEY_space => PasswordKey::Space,
            keysyms::KEY_ISO_Left_Tab | keysyms::KEY_Left | keysyms::KEY_Up => PasswordKey::Previous,
            keysyms::KEY_Tab if mods.shift => PasswordKey::Previous,
            keysyms::KEY_Tab | keysyms::KEY_Right | keysyms::KEY_Down => PasswordKey::Next,
            _ => return,
        };
        // At the end only Escape is left.
        let did = match self.shell.closing.is_open() {
            true => self.shell_do(|f| f.closing_key(key)),
            false => (key == PasswordKey::Escape && self.can_still_stop()).then_some(ClosingDid::Cancel),
        };
        self.closing_did(did);
    }

    fn can_still_stop(&self) -> bool {
        self.closing.now.as_ref().is_some_and(|closing| !matches!(closing.stage, Stage::Told { .. }))
    }

    /// Who hears a key now: the card, or the app that stays, once you have clicked it.
    pub(crate) fn closing_has_keys(&self) -> bool {
        self.is_closing() && !self.shell.closing.lent()
    }

    /// True when a button belongs to the card, or to nothing: only the windows that stay can be used.
    pub(crate) fn closing_button(&mut self, code: u32, state: ButtonState) -> bool {
        if state == ButtonState::Released {
            let Some(at) = self.closing.buttons.iter().position(|held| *held == code) else { return false };
            self.closing.buttons.swap_remove(at);
            let did = self.shell_do(|f| f.closing_release(f.pointer));
            self.closing_did(did);
            return true;
        }
        if !self.is_closing() {
            return false;
        }
        if self.closing_lends_to(self.pointer_location) {
            return false;
        }
        let on_card = self.shell.closing_contains(self.hud_point(self.pointer_location));
        self.closing.buttons.push(code);
        self.shell_do(|f| {
            if on_card {
                f.closing_lends_keys(false);
            }
            f.closing_press(f.pointer);
        });
        true
    }

    /// An app that stays was pressed at `at`: it has the keys now, until the card is pressed.
    pub(crate) fn closing_lends_to(&mut self, at: Point<f64, Logical>) -> bool {
        let lends = self.shell.closing.is_open() && !self.shell.hud_at(self.hud_point(at)) && self.stays_at(at);
        if lends {
            self.shell_do(|f| f.closing_lends_keys(true));
        }
        lends
    }

    fn stays_at(&self, at: Point<f64, Logical>) -> bool {
        let Some(hit) = raycast_entity(self, at) else { return false };
        let window = self.window_entity(hit.entity);
        let Some(owner) = self.world.get::<&WaylandSurface>(window).ok().and_then(|s| self.owner_of(&s.surface)) else { return false };
        self.closing.now.as_ref().is_some_and(|closing| closing.apps.iter().any(|app| app.owner == owner && app.is != AppIs::Closed))
    }

    /// For `orb_state`.
    pub(crate) fn closing_report(&self) -> serde_json::Value {
        let Some(closing) = &self.closing.now else { return serde_json::Value::Null };
        serde_json::json!({
            "how": closing.how.label(),
            "stage": match closing.stage {
                Stage::Waits => "waits",
                Stage::Insists => "insists",
                Stage::Ends { .. } => "ends",
                Stage::Told { .. } => "told",
            },
            "anyway": closing.anyway,
            "apps": closing.apps.iter().map(|app| serde_json::json!({ "name": app.name, "is": format!("{:?}", app.is), "windows": app.windows, "asked": app.asked })).collect::<Vec<_>>(),
            "dim": self.closing.dim,
        })
    }
}

fn capitalized(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map_or_else(|| "Something".to_string(), |first| first.to_uppercase().chain(letters).collect())
}

#[cfg(test)]
#[path = "../tests/state/closing.rs"]
mod tests;
