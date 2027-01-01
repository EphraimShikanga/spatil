//! The question for a password, as the compositor sees it: it holds the letters, and nobody else hears a key.

use std::collections::VecDeque;
use std::path::Path;
use std::time::{Duration, Instant};

use smithay::backend::input::ButtonState;
use smithay::input::keyboard::xkb::compose::{self, State as Compose};
use smithay::input::keyboard::xkb;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::input::pointer::AxisFrame;
use smithay::reexports::calloop::channel::{Event, channel};
use smithay::utils::{Logical, Point};
use spatil_config::Action;
use spatil_services::polkit::{self, PasswordAgent, PasswordEvent, Request};
use spatil_services::sanitize::sanitize;
use spatil_services::secret::Secret;
use spatil_shell::password::{Asked, Did, PasswordKey};

use crate::handlers::foreign_toplevel_list::title_and_app_id;
use crate::outputs::OutputSlot;
use crate::redraw::Next;
use crate::scene::components::WaylandSurface;
use crate::shell::launch;
use crate::shell::privacy::lineage;
use crate::state::SpatilState;

/// How often an app that captures the screen gets a picture meanwhile. On a clock of its own, or the
/// number of pictures would tell how many letters were typed.
const PICTURES_EVERY: Duration = Duration::from_millis(250);
/// For tests: a program or a socket in the place of polkit's helper. The real session never looks at it.
const STAND_IN: &str = "SPATIL_TEST_PASSWORD_HELPER";

#[derive(Default)]
pub struct PasswordHost {
    agent: Option<PasswordAgent>,
    asked: Option<Request>,
    typed: Option<Secret>,
    /// What has to wait until the last card is gone and your hands are free.
    later: VecDeque<PasswordEvent>,
    /// The monitor it is on, when that isn't the orb's.
    on: Option<String>,
    crossed: bool,
    was_open: bool,
    /// Where a held pointer was when it opened, to give back.
    held_at: Option<Point<f64, Logical>>,
    /// Buttons that went down here.
    buttons: Vec<u32>,
    /// Backspace, held down. No letter repeats: it would have to be kept for that.
    repeat: Option<(u32, Instant)>,
    /// An accent that waits for its letter.
    compose: Option<Compose>,
    /// The agent was told that the screen is locked.
    closed: bool,
    next_picture: Option<Instant>,
}

pub(crate) fn works_meanwhile(action: &Action) -> bool {
    matches!(
        action,
        Action::ChangeVt(_)
            | Action::Volume(_)
            | Action::VolumeMute
            | Action::MicMute
            | Action::Brightness(_)
            | Action::Media(_)
            | Action::Layout(_)
            | Action::Lock
    )
}

fn compose_state() -> Option<Compose> {
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()));
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let table = compose::Table::new_from_locale(&context, &locale.unwrap_or_else(|| "C.UTF-8".into()), compose::COMPILE_NO_FLAGS).ok()?;
    Some(Compose::new(&table, compose::STATE_NO_FLAGS))
}

/// The letter a key types, if it types one now.
fn letter(compose: Option<&mut Compose>, sym: Keysym) -> Option<char> {
    let Some(compose) = compose else { return sym.key_char() };
    compose.feed(sym);
    match compose.status() {
        compose::Status::Nothing => sym.key_char(),
        compose::Status::Composed => compose.keysym().and_then(|sym| sym.key_char()),
        compose::Status::Composing | compose::Status::Cancelled => None,
    }
}

impl SpatilState {
    /// Registers with polkit, or takes Spatil off its list, as `[passwords] enabled` says.
    pub(crate) fn follow_password_setting(&mut self) {
        let real = crate::backend::real_session() && !crate::shell::session::dry_run_now();
        let helper = std::env::var_os(STAND_IN).filter(|path| !crate::backend::real_session() && !path.is_empty()).map(Into::into);
        let wanted = self.config.passwords.enabled && crate::shell::services::live_services() && (real || helper.is_some());
        if !wanted {
            self.passwords.agent = None;
            return self.drop_password();
        }
        if self.passwords.agent.is_some() {
            return;
        }
        let (tx, rx) = channel::<PasswordEvent>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
            if let Event::Msg(event) = event {
                state.wake("a password is asked for");
                state.password_event(event);
            }
        });
        if let Err(err) = inserted {
            return tracing::warn!("passwords: could not listen for the agent: {err}");
        }
        let start = |cmd: &mut std::process::Command| {
            launch::apply_child_env(cmd);
            launch::start(cmd)
        };
        self.passwords.agent = polkit::spawn(polkit::Config { helper, start }, tx);
        self.passwords.closed = false;
    }

    /// The monitor the card has taken the orb to.
    pub(crate) fn password_slot(&self) -> Option<&OutputSlot> {
        self.outputs.by_name(self.passwords.on.as_deref()?).filter(|_| self.passwords.crossed)
    }

    /// The monitor the card is on, or on its way to.
    pub(crate) fn password_output(&self) -> Option<String> {
        self.passwords.on.clone().or_else(|| self.orb_slot().map(|slot| slot.name().to_string()))
    }

    /// Nobody is asked while the screen is locked, or about to be.
    fn nobody_is_asked(&self) -> bool {
        self.session_locked() || self.locker_starts()
    }

    fn password_event(&mut self, event: PasswordEvent) {
        let mine = |id: u64| self.passwords.asked.as_ref().is_some_and(|asked| asked.id == id);
        if let PasswordEvent::Ended { id } = event {
            self.passwords.later.retain(|event| event.id() != id);
        } else if !self.passwords.later.is_empty() {
            return self.passwords.later.push_back(event);
        }
        match event {
            PasswordEvent::Asked(_) if self.shell.password.out() || self.handling_a_window() => self.passwords.later.push_back(event),
            PasswordEvent::Asked(request) => self.ask_for_password(request),
            PasswordEvent::Wants { id, text } if mine(id) => self.shell_do(|f| f.password_wanted(&text)),
            PasswordEvent::Says { id, text, error } if mine(id) => self.shell_do(|f| f.password_said(&text, error)),
            PasswordEvent::Wrong { id } if mine(id) => self.shell_do(|f| f.password_wrong()),
            PasswordEvent::Broken { id } if mine(id) => {
                self.forget_typed();
                self.shell_do(|f| f.password_broken());
            }
            PasswordEvent::Ended { id } if mine(id) => {
                (self.passwords.asked, self.passwords.typed, self.passwords.compose) = (None, None, None);
                self.shell_do(|f| f.close_password());
                self.follow_password();
            }
            _ => {}
        }
    }

    fn ask_for_password(&mut self, request: Request) {
        let id = request.id;
        let typed = Secret::new();
        if let Err(err) = &typed {
            tracing::warn!("passwords: refused, as there is no memory that is safe from swap: {err}");
        }
        let (Ok(typed), false) = (typed, self.nobody_is_asked()) else {
            self.tell_agent(|agent| agent.refuse(id));
            return;
        };
        let here = self.outputs.at(self.pointer_location).map(|slot| slot.name().to_string());
        let home = self.orb_slot().map(|slot| slot.name().to_string());
        // An app that has the whole screen could show a card like this one.
        for name in [&here, &home].into_iter().flatten() {
            if let Some(window) = self.fullscreen_on(name) {
                self.step_out(window);
            }
        }
        self.finish_renaming(false);
        let way = here.as_deref().and_then(|name| self.way_to(name));
        self.passwords.on = here.filter(|name| home.as_deref().is_some_and(|home| home != name));
        self.passwords.held_at = self.pointer_locked().then_some(self.pointer_location);
        self.passwords.compose = compose_state();
        self.passwords.typed = Some(typed);
        self.passwords.next_picture = None;
        let asked = self.words_for(&request);
        self.passwords.asked = Some(request);
        self.shell_do(|f| f.open_password(asked, way));
        self.follow_password();
    }

    fn words_for(&mut self, request: &Request) -> Asked {
        let process = request.pid.and_then(|pid| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()).map(|name| sanitize(&name));
        let mut facts = vec![("Action", request.action.clone())];
        facts.extend(request.command.clone().map(|command| ("Command", command)));
        if let Some(pid) = request.pid {
            facts.push(("Program", process.as_ref().map_or_else(|| format!("process {pid}"), |name| format!("{name}, process {pid}"))));
        }
        Asked {
            from: request.pid.and_then(|pid| self.app_behind(pid)).or(process),
            wants: request.message.clone(),
            people: request.people.iter().map(|person| person.name.clone()).collect(),
            facts,
        }
    }

    /// The app whose window a process, or the one that started it, belongs to.
    fn app_behind(&mut self, pid: u32) -> Option<String> {
        let windows: Vec<_> = self.world.query::<&WaylandSurface>().iter().map(|(_, window)| window.surface.clone()).collect();
        let owners: Vec<_> = windows.iter().filter_map(|surface| Some((self.process_of(surface)?, surface))).collect();
        let own = std::process::id();
        let family = lineage(Path::new("/proc"), pid).into_iter().take_while(|pid| *pid != own);
        let surface = family.into_iter().find_map(|pid| owners.iter().find(|(owner, _)| *owner == pid))?.1;
        let (_, app_id) = title_and_app_id(surface);
        (!app_id.is_empty()).then(|| sanitize(&self.app_name(&app_id)))
    }

    fn tell_agent(&self, tell: impl FnOnce(&PasswordAgent)) {
        if let Some(agent) = self.passwords.agent.as_ref() {
            tell(agent);
        }
    }

    fn forget_typed(&mut self) {
        if let Some(typed) = self.passwords.typed.as_mut() {
            typed.clear();
        }
        if let Some(compose) = self.passwords.compose.as_mut() {
            compose.reset();
        }
    }

    /// The card is gone at once, with what was typed.
    pub(crate) fn drop_password(&mut self) {
        let waiting = std::mem::take(&mut self.passwords.later).into_iter().filter_map(|event| match event {
            PasswordEvent::Asked(request) => Some(request.id),
            _ => None,
        });
        for id in self.passwords.asked.take().map(|asked| asked.id).into_iter().chain(waiting) {
            self.tell_agent(|agent| agent.refuse(id));
        }
        (self.passwords.typed, self.passwords.compose) = (None, None);
        if self.shell.password.out() {
            self.shell.drop_password();
            (self.passwords.on, self.passwords.crossed) = (None, false);
            self.sync_hud();
        }
        self.follow_password();
    }

    fn password_did(&mut self, did: Option<Did>) {
        let Some((did, id)) = did.zip(self.passwords.asked.as_ref().map(|asked| asked.id)) else { return };
        match did {
            Did::Refuse => self.tell_agent(|agent| agent.refuse(id)),
            Did::Again => {
                let person = self.shell.password.person();
                self.tell_agent(|agent| agent.again(id));
                self.shell_do(|f| f.password_starts(person));
            }
            Did::Person(index) => {
                self.forget_typed();
                self.tell_agent(|agent| agent.person(id, index));
                self.shell_do(|f| f.password_starts(index));
            }
            Did::Answer => match (self.passwords.typed.take(), Secret::new()) {
                (Some(secret), Ok(next)) => {
                    self.passwords.typed = Some(next);
                    self.tell_agent(|agent| agent.answer(id, secret));
                    self.shell_do(|f| f.password_checks());
                }
                (_, Err(err)) => {
                    tracing::warn!("passwords: refused, as there is no memory that is safe from swap: {err}");
                    self.tell_agent(|agent| agent.refuse(id));
                }
                (None, _) => {}
            },
        }
    }

    /// Tells the agent when the screen is locked and when it is open again. True: nobody is asked now.
    pub(crate) fn close_to_questions(&mut self) -> bool {
        let closed = self.nobody_is_asked();
        if std::mem::replace(&mut self.passwords.closed, closed) != closed {
            self.tell_agent(|agent| agent.closed(closed));
        }
        closed
    }

    /// Every frame, before the shell.
    pub(crate) fn tick_password_host(&mut self) -> Next {
        let closed = self.close_to_questions();
        let gone = self.passwords.on.as_deref().is_some_and(|name| self.outputs.by_name(name).is_none());
        let pending = self.shell.password.out() || self.passwords.asked.is_some() || !self.passwords.later.is_empty();
        if closed && pending || gone {
            self.drop_password();
        }
        if !self.shell.password.out() && !self.handling_a_window() {
            for event in std::mem::take(&mut self.passwords.later) {
                self.password_event(event);
            }
        }
        if !self.shell.password.out() {
            return Next::Rest;
        }
        let layouts = self.config.keyboard.xkb_layout.contains(',');
        let layout = layouts.then(|| self.current_layout().1);
        let caps = self.seat.get_keyboard().is_some_and(|keyboard| keyboard.modifier_state().caps_lock);
        self.shell.password_keyboard(caps, layout);
        let (now, rate) = (Instant::now(), self.config.keyboard.repeat_rate.max(1) as u32);
        if let Some((_, next)) = self.passwords.repeat.as_mut().filter(|(_, next)| *next <= now) {
            *next = now + Duration::from_secs(1) / rate;
            self.take_letter_back(false);
        }
        let pictures = self.capture.orders.busy().then(|| *self.passwords.next_picture.get_or_insert(now));
        Next::at(self.passwords.repeat.map(|(_, next)| next)).or(Next::at(pictures))
    }

    /// Follows the orb to the card's monitor and back. True if it has just gone to the other.
    pub(crate) fn password_crossed(&mut self) -> bool {
        let crossed = self.shell.password.crossed();
        if !self.shell.password.out() {
            self.passwords.on = None;
        }
        std::mem::replace(&mut self.passwords.crossed, crossed) != crossed
    }

    /// What output `name` shows isn't what others get: the card is on it.
    pub(crate) fn keeps_apart(&self, name: &str) -> bool {
        self.shell.password.out() && self.hud_slot().is_some_and(|slot| slot.name() == name)
    }

    /// Whether apps that capture output `name` get this frame. Always, unless the card is on it.
    pub(crate) fn picture_is_due(&mut self, name: &str) -> bool {
        if !self.keeps_apart(name) {
            return true;
        }
        let now = Instant::now();
        let due = self.passwords.next_picture.is_none_or(|at| at <= now);
        if due {
            self.passwords.next_picture = Some(now + PICTURES_EVERY);
        }
        due
    }

    fn follow_password(&mut self) {
        let open = self.shell.password.is_open();
        if std::mem::replace(&mut self.passwords.was_open, open) == open {
            return;
        }
        if open {
            self.shell.hide_hint();
        } else {
            self.passwords.repeat = None;
            if let Some(at) = self.passwords.held_at.take() {
                self.pointer_location = at;
            }
        }
        if !self.session_locked() {
            self.point_if_still();
        }
    }

    fn take_letter_back(&mut self, all: bool) {
        if !self.shell.password.takes_text() {
            return;
        }
        let Some(typed) = self.passwords.typed.as_mut() else { return };
        if all {
            typed.clear();
        } else {
            typed.pop();
        }
        let letters = typed.letters();
        self.shell_do(|f| f.password_letters(letters));
    }

    /// A key for the card.
    pub(crate) fn password_keysym(&mut self, code: u32, sym: Keysym, mods: ModifiersState) {
        if sym.is_modifier_key() {
            return;
        }
        self.passwords.repeat = None;
        let key = match sym.raw() {
            keysyms::KEY_Escape => PasswordKey::Escape,
            keysyms::KEY_Return | keysyms::KEY_KP_Enter => PasswordKey::Enter,
            keysyms::KEY_ISO_Left_Tab => PasswordKey::Previous,
            keysyms::KEY_Tab if mods.shift => PasswordKey::Previous,
            keysyms::KEY_Tab => PasswordKey::Next,
            keysyms::KEY_Up | keysyms::KEY_KP_Up => PasswordKey::Up,
            keysyms::KEY_Down | keysyms::KEY_KP_Down => PasswordKey::Down,
            keysyms::KEY_space if !self.shell.password.at_the_field() => PasswordKey::Space,
            keysyms::KEY_BackSpace => {
                if !mods.ctrl && self.config.keyboard.repeat_rate > 0 {
                    let delay = Duration::from_millis(self.config.keyboard.repeat_delay.max(1) as u64);
                    self.passwords.repeat = Some((code, Instant::now() + delay));
                }
                return self.take_letter_back(mods.ctrl);
            }
            keysyms::KEY_u | keysyms::KEY_U if mods.ctrl => return self.take_letter_back(true),
            _ if mods.ctrl || mods.alt || mods.logo => return,
            _ => return self.type_letter(sym),
        };
        let did = self.shell_do(|f| f.password_key(key));
        self.password_did(did);
    }

    fn type_letter(&mut self, sym: Keysym) {
        if !self.shell.password.takes_text() {
            return;
        }
        let Some(letter) = letter(self.passwords.compose.as_mut(), sym).filter(|letter| !letter.is_control()) else { return };
        let Some(typed) = self.passwords.typed.as_mut() else { return };
        typed.push(letter);
        let letters = typed.letters();
        self.shell_do(|f| f.password_letters(letters));
    }

    pub(crate) fn password_key_up(&mut self, code: u32) {
        self.passwords.repeat.take_if(|(held, _)| *held == code);
    }

    /// True when a button belongs to the card: every press while it is open, and its release.
    pub(crate) fn password_button(&mut self, code: u32, state: ButtonState) -> bool {
        if state == ButtonState::Pressed {
            if !self.shell.password.is_open() {
                return false;
            }
            self.passwords.buttons.push(code);
            self.shell_do(|f| f.password_press(f.pointer));
            return true;
        }
        let Some(at) = self.passwords.buttons.iter().position(|held| *held == code) else { return false };
        self.passwords.buttons.swap_remove(at);
        let did = self.shell_do(|f| f.password_release(f.pointer));
        self.password_did(did);
        true
    }

    /// True when a scroll belongs to the card.
    pub(crate) fn password_axis(&mut self, frame: &AxisFrame) -> bool {
        if !self.shell.password.is_open() {
            return false;
        }
        self.travel.scroll_began(frame);
        let (notches, pixels) = match frame.v120 {
            Some((_, v120)) => (v120 as f32 / 120.0, 0.0),
            None => (0.0, frame.axis.1 as f32),
        };
        self.shell_do(|f| f.password_scroll(notches, pixels));
        true
    }

    /// What the card says, for tests: rects are in the layout of every monitor.
    pub(crate) fn password_contents(&self) -> serde_json::Value {
        let mut report = self.shell.password_contents();
        let (k, at) = (self.shell_divisor(), self.hud_slot().map(|slot| slot.position.to_f64()).unwrap_or_default());
        let place = |rect: &mut serde_json::Value| {
            for (value, from) in rect.as_array_mut().into_iter().flatten().zip([at.x, at.y, 0.0, 0.0]) {
                *value = (value.as_f64().unwrap_or_default() * k + from).into();
            }
        };
        for name in ["field", "details", "refuse", "allow"] {
            place(&mut report["rects"][name]);
        }
        report["rects"]["people"].as_array_mut().into_iter().flatten().for_each(place);
        report
    }
}

#[cfg(test)]
#[path = "../tests/state/password.rs"]
mod tests;
