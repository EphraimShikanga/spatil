//! The app drawer's host: when it may open, on which monitor, and what it hears.

use std::time::{Duration, Instant};

use smithay::backend::input::ButtonState;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::input::pointer::AxisFrame;
use smithay::utils::{Logical, Point, Rectangle};
use spatil_config::{Action, KeyCombo};
use spatil_shell::card::Panel;
use spatil_shell::drawer::DrawerKey;
use spatil_shell::flight::Crossing;
use spatil_shell::finds::{DrawerWindow, DrawerWorkspace};
use spatil_services::running::app_label;
use spatil_services::sanitize::sanitize;

use crate::handlers::foreign_toplevel_list::title_and_app_id;
use crate::input::drag::BTN_RIGHT;
use crate::outputs::OutputSlot;
use crate::scene::components::{LastUsed, WaylandSurface};
use crate::redraw::Next;
use crate::state::SpatilState;

#[derive(Default)]
pub struct DrawerHost {
    /// The monitor it is on, when that isn't the orb's.
    on: Option<String>,
    /// The orb had crossed to that monitor in the last frame.
    crossed: bool,
    was_open: bool,
    /// Where a held pointer was when it opened, to give back.
    held_at: Option<Point<f64, Logical>>,
    repeat: Option<Repeat>,
    /// The panel to open once the orb is back in its corner.
    then: Option<Panel>,
}

/// A key held down in the drawer, or in the control centre.
pub(super) struct Repeat {
    pub code: u32,
    pub sym: Keysym,
    pub mods: ModifiersState,
    pub next: Instant,
}

/// What still works as it does without the drawer, which stays open.
pub(crate) fn leaves_the_drawer_open(action: &Action) -> bool {
    matches!(
        action,
        Action::AppDrawer
            | Action::ChangeVt(_)
            | Action::Volume(_)
            | Action::VolumeMute
            | Action::MicMute
            | Action::Brightness(_)
            | Action::Media(_)
            | Action::Layout(_)
            | Action::Lock
            | Action::Screenshot(_)
            | Action::BugBundle
            | Action::StopSharing
            | Action::Record
            | Action::ScreenOff
            | Action::Magnifier(_)
    )
}

/// Out over `from`'s edge nearest to `to`, and in over the edge of `to` it meets. `orb` is where
/// it starts. All in the layout of every monitor; None if they lie over each other.
fn crossing(from: Rectangle<i32, Logical>, to: Rectangle<i32, Logical>, orb: Point<f64, Logical>, size: f64) -> Option<[Point<f64, Logical>; 2]> {
    let (from, to) = (from.to_f64(), to.to_f64());
    let end = |r: Rectangle<f64, Logical>| (r.loc.x + r.size.w, r.loc.y + r.size.h);
    let ((right, bottom), (to_right, to_bottom)) = (end(from), end(to));
    let within = |at: f64, low: f64, high: f64| at.clamp(low + size.min((high - low) * 0.5), high - size.min((high - low) * 0.5));
    // Where both have an edge, else as near to that as each comes.
    let (y, x) = (within(orb.y, to.loc.y, to_bottom), within(orb.x, to.loc.x, to_right));
    let (from_y, from_x) = (within(y, from.loc.y, bottom), within(x, from.loc.x, right));
    let ways = [
        (to.loc.x - right, [(right + size, from_y), (to.loc.x - size, y)]),
        (from.loc.x - to_right, [(from.loc.x - size, from_y), (to_right + size, y)]),
        (to.loc.y - bottom, [(from_x, bottom + size), (x, to.loc.y - size)]),
        (from.loc.y - to_bottom, [(from_x, from.loc.y - size), (x, to_bottom + size)]),
    ];
    let way = ways.into_iter().filter(|(gap, _)| *gap >= 0.0).min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(way.1.map(Point::from))
}

impl SpatilState {
    /// The monitor an open drawer has taken the orb to.
    pub(crate) fn drawer_slot(&self) -> Option<&OutputSlot> {
        self.outputs.by_name(self.drawer.on.as_deref()?).filter(|_| self.drawer.crossed)
    }

    /// The monitor the drawer is on, or on its way to.
    pub(crate) fn drawer_output(&self) -> Option<String> {
        self.drawer.on.clone().or_else(|| self.orb_slot().map(|slot| slot.name().to_string()))
    }

    /// A tap on a modifier, or the drawer's own button, may do something now.
    pub(super) fn may_tap(&self) -> bool {
        !self.is_closing()
            && !self.travel.going()
            && !self.handling_a_window()
            && !self.renaming()
            && !self.shell.orb_dragging()
            && !self.seat.get_pointer().is_some_and(|p| p.is_grabbed())
    }

    /// The modifier `sym` was tapped.
    pub(crate) fn tapped(&mut self, sym: u32) {
        let Some(action) = KeyCombo::tap(sym).and_then(|combo| self.keybindings.get(&combo)).cloned() else { return };
        if self.may_tap() && !self.shortcuts_inhibited() {
            self.run_action(action);
        }
    }

    pub(crate) fn toggle_drawer(&mut self) {
        if self.shell.drawer.is_open() {
            self.shell_do(|f| f.close_drawer());
        } else {
            self.open_drawer();
        }
    }

    fn open_drawer(&mut self) {
        if !self.shell.params.enabled || !self.may_tap() {
            return;
        }
        let here = self.outputs.at(self.pointer_location).map(|slot| slot.name().to_string());
        let way = here.as_deref().and_then(|name| self.way_to(name));
        if !self.shell.drawer.out() {
            self.drawer.on = here.filter(|name| self.orb_slot().is_some_and(|orb| orb.name() != name));
        }
        self.drawer.then = None;
        self.drawer.held_at = self.pointer_locked().then_some(self.pointer_location);
        self.shell_do(|f| f.open_drawer(way));
        // Before the first letter: what comes later leaves the lit row where it was.
        self.show_what_is_open();
        self.follow_drawer();
    }

    /// From the orb's corner to the monitor called `name`, if that is another.
    pub(super) fn way_to(&self, name: &str) -> Option<Crossing> {
        let (from, to) = (self.orb_slot()?, self.outputs.by_name(name)?);
        if from.name() == to.name() {
            return None;
        }
        let units = |slot: &OutputSlot| slot.shell_scale(self.config.seeing.size) / slot.scale;
        let (home, there) = (units(from), units(to));
        let orb = self.shell.orb_rect().map_or([0.0; 2], |r| [r.x as f64 + r.w as f64 * 0.5, r.y as f64 + r.h as f64 * 0.5]);
        let orb = from.rect().loc.to_f64() + Point::from((orb[0] * home, orb[1] * home));
        let local = |at: Point<f64, Logical>, slot: &OutputSlot, k: f64| {
            let at = at - slot.rect().loc.to_f64();
            [(at.x / k) as f32, (at.y / k) as f32]
        };
        let middle = |r: Rectangle<i32, Logical>| r.loc.to_f64() + r.size.to_f64().downscale(2.0).to_point();
        let size = self.shell.params.size as f64 * home;
        // Monitors that lie over each other have no edge between them: it comes from above.
        let up = |r: Rectangle<i32, Logical>| Point::from((middle(r).x, r.loc.y as f64 - size));
        let [out, into] = crossing(from.rect(), to.rect(), orb, size).unwrap_or([up(from.rect()), up(to.rect())]);
        Some(Crossing { out: local(out, from, home), into: local(into, to, there) })
    }

    /// Every frame, once the shell has moved: follows the orb to the drawer's monitor and back.
    /// True if it has just gone to the other.
    pub(crate) fn drawer_crossed(&mut self) -> bool {
        let crossed = self.shell.drawer.crossed();
        if !self.shell.drawer.out() {
            self.drawer.on = None;
            if let Some(panel) = self.drawer.then.take().filter(|_| !self.session_locked()) {
                self.shell_do(|f| {
                    f.open_orb();
                    f.card_push(panel);
                    f.take_keys();
                });
            }
        }
        std::mem::replace(&mut self.drawer.crossed, crossed) != crossed
    }

    /// Every frame, before the shell: what ends the drawer, keys held in it, and the pointer, which
    /// is nobody else's while it is open.
    pub(crate) fn tick_drawer(&mut self) -> Next {
        let gone = self.drawer.on.as_deref().is_some_and(|name| self.outputs.by_name(name).is_none());
        if self.shell.drawer.out() && (self.session_locked() || gone || !self.shell.params.enabled) {
            self.drop_drawer();
        }
        self.repeat_drawer_key();
        self.follow_drawer();
        Next::at(self.drawer.repeat.as_ref().map(|repeat| repeat.next))
    }

    /// It is gone at once, with what was typed.
    pub(crate) fn drop_drawer(&mut self) {
        self.shell.drop_drawer();
        (self.drawer.on, self.drawer.crossed) = (None, false);
        self.sync_hud();
        self.follow_drawer();
    }

    /// Every frame while the drawer is out: the windows and workspaces there are to find.
    pub(crate) fn show_what_is_open(&mut self) {
        if !self.shell.drawer.out() {
            return;
        }
        let windows = self.window_order().into_iter().filter_map(|window| self.window_in_drawer(window)).collect();
        let villages = self.villages.villages().iter();
        let workspaces = villages
            .map(|village| DrawerWorkspace {
                number: village.number,
                name: sanitize(&village.name()),
                windows: self.villages.in_village(village.number).len(),
            })
            .collect();
        self.shell.set_open(windows, workspaces);
    }

    fn window_in_drawer(&self, window: hecs::Entity) -> Option<DrawerWindow> {
        let (surface, id) = self.world.get::<&WaylandSurface>(window).map(|s| (s.surface.clone(), s.window_id)).ok()?;
        let (title, app_id) = title_and_app_id(&surface);
        let app = self.apps.list.iter().find(|app| app.is_called(&app_id));
        let app_name = match app {
            Some(app) => app.name.clone(),
            None if app_id.is_empty() => "A window".to_string(),
            None => app_label(Some(&app_id)),
        };
        let village = self.villages.address_of(window).and_then(|address| self.villages.village(address.village));
        Some(DrawerWindow {
            id,
            title: sanitize(&title),
            app: app.map(|app| app.id.clone()),
            app_name: sanitize(&app_name),
            workspace: village.map(|village| sanitize(&village.name())),
            used: self.world.get::<&LastUsed>(window).ok().map(|used| used.0),
        })
    }

    /// Goes to a window that was picked, as it was when you left it.
    pub(crate) fn found_window(&mut self, id: u32) {
        let Some(window) = self.entity_for_window_id(id) else { return };
        if self.fullscreen_here() != Some(window) {
            self.take_up(window);
        }
    }

    /// The card opens on `panel` as soon as the orb is home. A fullscreen window there steps back.
    pub(crate) fn open_when_home(&mut self, panel: Panel) {
        self.drawer.then = Some(panel);
        let home = self.orb_slot().map(|slot| slot.name().to_string());
        if let Some(window) = home.and_then(|home| self.fullscreen_on(&home)) {
            self.step_out(window);
        }
    }

    /// The same for the control centre, which leaves that window where it is.
    pub(super) fn open_card_when_home(&mut self) {
        self.drawer.then = Some(Panel::Overview);
    }

    fn follow_drawer(&mut self) {
        let open = self.shell.drawer.is_open();
        if std::mem::replace(&mut self.drawer.was_open, open) == open {
            return;
        }
        if open {
            self.shell.hide_hint();
        } else {
            self.drawer.repeat = None;
            if let Some(at) = self.drawer.held_at.take() {
                self.pointer_location = at;
            }
        }
        if !self.session_locked() {
            self.point_if_still();
        }
    }

    /// A key for the open drawer.
    pub(crate) fn drawer_keysym(&mut self, code: u32, sym: Keysym, mods: ModifiersState) {
        if sym.is_modifier_key() {
            return;
        }
        let delay = Duration::from_millis(self.config.keyboard.repeat_delay.max(1) as u64);
        let repeats = !matches!(sym.raw(), keysyms::KEY_Return | keysyms::KEY_KP_Enter | keysyms::KEY_Escape);
        self.drawer.repeat = (repeats && self.config.keyboard.repeat_rate > 0).then(|| Repeat { code, sym, mods, next: Instant::now() + delay });
        self.press_in_drawer(sym, &mods);
    }

    pub(crate) fn drawer_key_up(&mut self, code: u32) {
        if self.drawer.repeat.as_ref().is_some_and(|repeat| repeat.code == code) {
            self.drawer.repeat = None;
        }
    }

    fn repeat_drawer_key(&mut self) {
        let Some(repeat) = self.drawer.repeat.as_mut().filter(|repeat| repeat.next <= Instant::now()) else { return };
        repeat.next = Instant::now() + Duration::from_secs(1) / self.config.keyboard.repeat_rate.max(1) as u32;
        let (sym, mods) = (repeat.sym, repeat.mods);
        if self.shell.drawer.is_open() && !self.shell.menu_is_open() {
            self.press_in_drawer(sym, &mods);
        }
    }

    fn press_in_drawer(&mut self, sym: Keysym, mods: &ModifiersState) {
        let key = match sym.raw() {
            keysyms::KEY_Up | keysyms::KEY_KP_Up => DrawerKey::Up,
            keysyms::KEY_Down | keysyms::KEY_KP_Down => DrawerKey::Down,
            keysyms::KEY_Left | keysyms::KEY_KP_Left => DrawerKey::Left,
            keysyms::KEY_Right | keysyms::KEY_KP_Right => DrawerKey::Right,
            keysyms::KEY_ISO_Left_Tab => DrawerKey::Previous,
            keysyms::KEY_Tab if mods.shift => DrawerKey::Previous,
            keysyms::KEY_Tab => DrawerKey::Next,
            keysyms::KEY_Prior | keysyms::KEY_KP_Prior => DrawerKey::PageUp,
            keysyms::KEY_Next | keysyms::KEY_KP_Next => DrawerKey::PageDown,
            keysyms::KEY_Home | keysyms::KEY_KP_Home => DrawerKey::Home,
            keysyms::KEY_End | keysyms::KEY_KP_End => DrawerKey::End,
            keysyms::KEY_BackSpace => DrawerKey::Backspace,
            keysyms::KEY_Delete | keysyms::KEY_KP_Delete => DrawerKey::Delete,
            keysyms::KEY_Return | keysyms::KEY_KP_Enter => DrawerKey::Enter,
            keysyms::KEY_Escape => DrawerKey::Escape,
            _ => {
                let typed = sym.key_char().filter(|c| !c.is_control() && !mods.ctrl && !mods.alt && !mods.logo);
                return typed.map_or((), |c| self.shell_do(|f| f.drawer_text(&c.to_string())));
            }
        };
        self.shell_do(|f| f.drawer_key(key));
        self.follow_drawer();
    }

    /// True when a button belongs to the drawer: every press while it is open, and its release.
    pub(crate) fn drawer_button(&mut self, code: u32, state: ButtonState) -> bool {
        if !self.shell.drawer.out() || self.shell.menu_is_open() && state == ButtonState::Pressed {
            return false;
        }
        if state == ButtonState::Released {
            let taken = self.shell_do(|f| f.drawer_release(f.pointer));
            self.follow_drawer();
            // One whose press closed the drawer is left to `travel_button`.
            return taken || self.shell.drawer.is_open();
        }
        if !self.shell.drawer.is_open() {
            return false;
        }
        let finger = self.cursor.touched;
        self.shell_do(|f| f.drawer_press(f.pointer, code == BTN_RIGHT, finger));
        if !self.shell.drawer.is_open() {
            self.travel.keep_button(code);
        }
        self.follow_drawer();
        true
    }

    /// True when a scroll belongs to the open drawer.
    pub(crate) fn drawer_axis(&mut self, frame: &AxisFrame) -> bool {
        if !self.shell.drawer.is_open() {
            return false;
        }
        self.travel.scroll_began(frame);
        if !self.shell.menu_is_open() {
            let (notches, pixels) = match frame.v120 {
                Some((_, v120)) => (v120 as f32 / 120.0, 0.0),
                None => (0.0, frame.axis.1 as f32),
            };
            self.shell_do(|f| f.drawer_scroll(notches, pixels));
        }
        true
    }

    /// What was typed and found, for tests: rects are in the layout of every monitor.
    pub(crate) fn drawer_contents(&self) -> serde_json::Value {
        let mut report = self.shell.drawer_contents();
        let (k, at) = (self.shell_divisor(), self.hud_slot().map(|slot| slot.position.to_f64()).unwrap_or_default());
        let place = |row: &mut serde_json::Value| {
            if let Some(rect) = row["rect"].as_array_mut() {
                for (value, from) in rect.iter_mut().zip([at.x, at.y, 0.0, 0.0]) {
                    *value = (value.as_f64().unwrap_or_default() * k + from).into();
                }
            }
        };
        report.get_mut("chosen").filter(|chosen| chosen.is_object()).map(place);
        report["rows"].as_array_mut().into_iter().flatten().for_each(place);
        report
    }
}

#[cfg(test)]
#[path = "../tests/state/drawer.rs"]
mod tests;
