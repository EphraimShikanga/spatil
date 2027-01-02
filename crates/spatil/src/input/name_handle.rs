//! A workspace's name as its handle: point at it, click it, open its menu, or type on it.

use std::time::{Duration, Instant};

use cgmath::{InnerSpace, Vector3};
use smithay::input::keyboard::{Keysym, keysyms};
use smithay::utils::{Logical, Point};
use spatil_hud::menu::MenuNode;
use spatil_hud::widgets::{InputKey, InputOutcome, TextInput};
use spatil_world::body::{Family, Place, Pose};
use spatil_world::scenery::{Spot, signs};

use crate::input::drag::{BTN_LEFT, BTN_RIGHT, TAP_SLOP};
use crate::input::raycast::{Ray, cursor_ray, raycast_entity};
use crate::redraw::Next;
use crate::state::SpatilState;
use crate::state::jobs::step_to;

pub(crate) const MENU: &str = "workspace";
const RENAME: i32 = 0;
const DELETE: i32 = 1;
const CONFIRM: i32 = 2;
/// A finger held still on a name this long opens its menu.
const LONG_PRESS: Duration = Duration::from_millis(500);
/// How long a name takes to brighten under the pointer.
const HOVER_MS: f32 = 120.0;
/// As much as a name can hold.
pub(crate) const LONGEST: usize = 64;
/// How far from a name on the floor you can read it, in units.
const READS_FROM: f32 = 1.6;

#[derive(Default)]
pub struct NameHandle {
    /// The name under the pointer, and how bright each one is for it, 0 to 1.
    over: Option<u32>,
    glow: std::collections::BTreeMap<u32, f32>,
    press: Option<Press>,
    /// Whose menu is open.
    menu: Option<u32>,
    renaming: Option<Renaming>,
}

#[derive(Clone, Copy)]
struct Press {
    village: u32,
    at: Point<f64, Logical>,
    /// How far ahead of you the name is.
    distance: f32,
    since: Instant,
    finger: bool,
}

struct Renaming {
    village: u32,
    input: TextInput,
    /// All of it is selected: the first key replaces it.
    selected: bool,
    /// Where you were, if you had to move to see the name.
    before: Option<Place>,
    /// The output whose focused windows stepped back for it.
    over: Option<String>,
}

/// The name being typed: its text, where the caret is, and whether all of it is selected.
#[derive(Debug, Clone, PartialEq)]
pub struct Typing {
    pub caret: usize,
    pub selected: bool,
}

pub struct NameUnder {
    pub village: u32,
    pub distance: f32,
    /// On the "..." beside it.
    pub dots: bool,
}

impl NameHandle {
    pub(crate) fn glow(&self, village: u32) -> f32 {
        self.glow.get(&village).copied().unwrap_or(0.0)
    }

    pub(crate) fn typed(&self, village: u32) -> Option<(String, Typing)> {
        let r = self.renaming.as_ref().filter(|r| r.village == village)?;
        Some((r.input.text.clone(), Typing { caret: r.input.cursor(), selected: r.selected }))
    }

    pub(crate) fn over(&self) -> Option<u32> {
        self.over
    }

    pub(crate) fn hovered(&self) -> bool {
        self.over.is_some()
    }
}

fn menu_rows(last: MenuNode) -> MenuNode {
    let rename = MenuNode { id: RENAME, label: "Rename".into(), ..MenuNode::default() };
    MenuNode { children: vec![rename, last], submenu: true, ..MenuNode::default() }
}

fn delete_row() -> MenuNode {
    MenuNode { id: DELETE, label: "Delete".into(), ..MenuNode::default() }
}

fn confirm_row(windows: usize) -> MenuNode {
    let label = if windows == 1 { "Close 1 window?".to_string() } else { format!("Close {windows} windows?") };
    MenuNode { id: CONFIRM, label, ..MenuNode::default() }
}

impl SpatilState {
    /// The name drawn at `at`, unless a window is in front of it or the pointer has other work.
    pub(crate) fn name_under(&self, at: Point<f64, Logical>) -> Option<NameUnder> {
        if self.busy_with_a_window() || self.names.renaming.is_some() || self.shell.menu_is_open() {
            return None;
        }
        let ray = cursor_ray(self, at)?;
        let camera = &self.outputs.at(at)?.camera;
        let (village, dots, hit) = self.wgpu_state.name_at(&ray, camera, self.names.over)?;
        let pose = self.wgpu_state.body.pose();
        let distance = (hit - pose.position).dot(pose.forward());
        self.nothing_before(at, &ray, hit).then_some(NameUnder { village, distance, dots })
    }

    /// Whether no window at `at` hides something in the world at `point`.
    fn nothing_before(&self, at: Point<f64, Logical>, ray: &Ray, point: Vector3<f32>) -> bool {
        let Some(window) = raycast_entity(self, at) else { return !self.in_the_gap(at) };
        let over = self.is_raised(self.family_root(self.window_entity(window.entity)));
        !over && (point - ray.origin).magnitude() < (window.world_hit - ray.origin).magnitude()
    }

    pub(crate) fn point_at_name(&mut self, over_hud: bool) {
        let at = self.pointer_location;
        let free = !over_hud && self.layer_surface_under(at).is_none();
        self.names.over = if free { self.name_under(at).map(|n| n.village) } else { None };
    }

    /// Every frame: names brighten and dim, a held finger opens the menu, and a menu or a name
    /// being typed ends with its workspace.
    pub(crate) fn tick_names_held(&mut self, dt_ms: f32) -> Next {
        if !self.shell.menu_is_open() {
            self.names.menu = None;
        }
        let gone = |n: u32| self.villages.village(n).is_none();
        if self.names.menu.is_some_and(gone) {
            self.shell.close_menu();
            self.names.menu = None;
        }
        if self.names.renaming.as_ref().is_some_and(|r| gone(r.village)) {
            self.finish_renaming(false);
        }
        if let Some(press) = self.names.press.filter(|p| p.finger && p.since.elapsed() >= LONG_PRESS) {
            self.names.press = None;
            self.travel.keep_button(BTN_LEFT);
            self.open_name_menu(press.village, press.at);
        }
        let step = if self.config.animation.enabled { dt_ms / HOVER_MS } else { 1.0 };
        let lit = self.names.menu.or(self.names.press.map(|p| p.village)).or(self.names.over);
        if let Some(village) = lit {
            self.names.glow.entry(village).or_insert(0.0);
        }
        let mut changes = false;
        self.names.glow.retain(|village, glow| {
            changes |= step_to(glow, if lit == Some(*village) { 1.0 } else { 0.0 }, step);
            *glow > 0.0
        });
        let press = self.names.press.filter(|press| press.finger).map(|press| press.since + LONG_PRESS);
        Next::moving(changes).or(Next::at(press))
    }

    /// True when the press was on a name.
    pub(crate) fn press_name(&mut self, button: u32) -> bool {
        if self.names.renaming.is_some() {
            // Anywhere else keeps what you typed.
            self.finish_renaming(true);
            self.travel.keep_button(button);
            return true;
        }
        let at = self.pointer_location;
        let Some(name) = self.name_under(at) else { return false };
        match button {
            BTN_LEFT if !name.dots => {
                self.names.press = Some(Press { village: name.village, at, distance: name.distance, since: Instant::now(), finger: self.cursor.touched });
            }
            BTN_LEFT | BTN_RIGHT => {
                self.travel.keep_button(button);
                self.open_name_menu(name.village, at);
            }
            _ => self.travel.keep_button(button),
        }
        true
    }

    /// The pointer moved with a name pressed: far enough, it is in your hands.
    pub(crate) fn drag_name(&mut self) -> bool {
        let Some(press) = self.names.press else { return false };
        let way = self.pointer_location - press.at;
        if way.x.hypot(way.y) > TAP_SLOP {
            self.names.press = None;
            self.pick_up_village(press.village, press.at, press.distance);
            return false;
        }
        true
    }

    /// A press on a name, let go where it was: you go there.
    pub(crate) fn release_name(&mut self, button: u32) -> bool {
        if button != BTN_LEFT {
            return false;
        }
        let Some(press) = self.names.press.take() else { return false };
        self.go_to_village(press.village);
        true
    }

    /// `workspace_menu`: for the one you are in, at its name if you can see it.
    pub(crate) fn open_workspace_menu(&mut self) {
        if self.session_locked() || self.drag.is_some() {
            return;
        }
        let Some(village) = self.village_here() else {
            return self.shell.show_hint("You are not in a workspace");
        };
        if self.names.menu.is_some() {
            self.shell.close_menu();
            return;
        }
        let middle = |s: &crate::outputs::OutputSlot| Point::from((s.position.x as f64 + s.size().0 / 2.0, s.position.y as f64 + s.size().1 / 2.0));
        let at = self.name_on_screen(village).or_else(|| self.hud_slot().map(middle));
        self.open_name_menu(village, at.unwrap_or(self.pointer_location));
        self.shell.menu_start();
    }

    fn open_name_menu(&mut self, village: u32, at: Point<f64, Logical>) {
        let Some(hud) = self.hud_slot() else { return };
        // The menu is the shell's, so it opens on the monitor the orb is on: as near as it gets.
        let (origin, (width, height)) = (hud.position.to_f64(), hud.size());
        let near: Point<f64, Logical> =
            (at.x.clamp(origin.x, origin.x + width - 1.0), at.y.clamp(origin.y, origin.y + height - 1.0)).into();
        let k = self.shell_divisor();
        let anchor = [((near.x - origin.x) / k) as f32, ((near.y - origin.y) / k) as f32, 1.0, 1.0];
        self.shell.open_menu(MENU.into(), format!("shell:{MENU}"), String::new(), menu_rows(delete_row()), anchor);
        self.names.menu = Some(village);
    }

    /// A line of the menu was chosen. "Delete" first asks, in its place.
    pub(crate) fn name_menu_chosen(&mut self, id: i32) {
        let Some(village) = self.names.menu else { return };
        let windows = self.villages.in_village(village).len();
        match id {
            RENAME => {
                self.shell.close_menu();
                self.names.menu = None;
                self.start_renaming(village);
            }
            DELETE if windows > 0 => self.shell.reword_menu(menu_rows(confirm_row(windows))),
            _ => {
                self.shell.close_menu();
                self.names.menu = None;
                self.delete_village(village);
            }
        }
    }

    /// Asks every app in it to close; it goes with the last of them, or at once if it is empty.
    pub(crate) fn delete_village(&mut self, village: u32) -> bool {
        if self.villages.village(village).is_none() {
            return false;
        }
        let windows = self.villages.in_village(village);
        self.villages.delete(village);
        for window in windows {
            if let Some(toplevel) = self.toplevel_for(window) {
                self.ask_to_close(&toplevel);
            }
        }
        true
    }

    /// Where a name can be seen on a monitor now, if anywhere.
    pub(crate) fn name_on_screen(&self, village: u32) -> Option<Point<f64, Logical>> {
        self.outputs.iter().find_map(|slot| {
            let (width, height) = slot.size();
            self.wgpu_state.name_middles(village, &slot.camera).into_iter().find_map(|[x, y]| {
                let inside = |v: f32| (-0.95..=0.95).contains(&v);
                let local = Point::<f64, Logical>::from(((x as f64 + 1.0) / 2.0 * width, (1.0 - y as f64) / 2.0 * height));
                let at = slot.position.to_f64() + local;
                let uncovered = || {
                    let ray = cursor_ray(self, at)?;
                    let (seen, _, hit) = self.wgpu_state.name_at(&ray, &slot.camera, None)?;
                    Some(seen == village && self.nothing_before(at, &ray, hit))
                };
                (inside(x) && inside(y) && uncovered() == Some(true)).then_some(at)
            })
        })
    }

    fn start_renaming(&mut self, village: u32) {
        let Some(name) = self.villages.village(village).map(|v| v.name()) else { return };
        let mut input = TextInput::default();
        input.insert(&name);
        let here = self.glass_here();
        let over = (self.name_on_screen(village).is_none() && self.clear_glass(&here)).then_some(here);
        let before = if self.name_on_screen(village).is_none() { self.go_and_see_name(village) } else { None };
        self.names.renaming = Some(Renaming { village, input, selected: true, before, over });
        self.names.over = None;
    }

    /// Steps back until the nearest name on the floor can be read, or in Aether turns to it.
    /// Returns where you were.
    fn go_and_see_name(&mut self, village: u32) -> Option<Place> {
        let place = self.wgpu_state.body.place();
        let layout = self.layout();
        let from = place.pose.position;
        let away = |at: Vector3<f32>| (at.x - from.x).hypot(at.z - from.z);
        let sign = signs(&layout, &self.villages)
            .into_iter()
            .filter(|s| s.village == village && (layout.family == Family::Open || s.spot != Spot::Above))
            .min_by(|a, b| away(a.at).total_cmp(&away(b.at)))?;
        if layout.family == Family::Open {
            self.look_at_point(sign.at);
        } else {
            let back = Vector3::new(sign.heading.sin(), 0.0, sign.heading.cos()) * READS_FROM;
            let position = Vector3::new(sign.at.x + back.x, from.y, sign.at.z + back.z);
            self.go_to_place(Place { pose: Pose { position, heading: sign.heading, pitch: 0.0, ..place.pose }, window: None });
        }
        Some(place)
    }

    pub(crate) fn renaming(&self) -> bool {
        self.names.renaming.is_some()
    }

    /// A key while you type a name.
    pub(crate) fn rename_key(&mut self, sym: Keysym) {
        let Some(renaming) = &mut self.names.renaming else { return };
        let key = match sym.raw() {
            keysyms::KEY_BackSpace => Some(InputKey::Backspace),
            keysyms::KEY_Delete | keysyms::KEY_KP_Delete => Some(InputKey::Delete),
            keysyms::KEY_Left | keysyms::KEY_KP_Left => Some(InputKey::Left),
            keysyms::KEY_Right | keysyms::KEY_KP_Right => Some(InputKey::Right),
            keysyms::KEY_Home | keysyms::KEY_KP_Home => Some(InputKey::Home),
            keysyms::KEY_End | keysyms::KEY_KP_End => Some(InputKey::End),
            keysyms::KEY_Return | keysyms::KEY_KP_Enter => Some(InputKey::Enter),
            keysyms::KEY_Escape => Some(InputKey::Escape),
            _ => None,
        };
        let typed = if key.is_none() { sym.key_char().filter(|c| !c.is_control()) } else { None };
        if key.is_none() && typed.is_none() {
            return;
        }
        let selected = std::mem::take(&mut renaming.selected);
        if selected && (typed.is_some() || matches!(key, Some(InputKey::Backspace | InputKey::Delete))) {
            renaming.input = TextInput::default();
        }
        if let Some(c) = typed.filter(|_| renaming.input.text.chars().count() < LONGEST) {
            renaming.input.insert(&c.to_string());
        }
        match key.map(|key| renaming.input.key(key)) {
            Some(InputOutcome::Submit) => self.finish_renaming(true),
            Some(InputOutcome::Cancel) => self.finish_renaming(false),
            _ => {}
        }
    }

    /// Keeps the new name or the old one, and takes you back to where you were.
    pub(crate) fn finish_renaming(&mut self, keep: bool) {
        let Some(renaming) = self.names.renaming.take() else { return };
        let was = self.villages.village(renaming.village).map(|v| v.name());
        let name = spatil_services::sanitize::sanitize_to(renaming.input.text.trim(), LONGEST);
        // Its own default name typed out again is no name.
        if keep && Some(&name) != was.as_ref() {
            self.villages.rename(renaming.village, &name);
        }
        if let Some(before) = renaming.before {
            self.go_to_place(before);
        }
        if let Some(output) = renaming.over {
            self.glasses.come_back(&output);
            self.settle_glass();
        }
    }

    pub(crate) fn names_report(&self) -> serde_json::Value {
        let typing = self.names.renaming.as_ref();
        serde_json::json!({
            "hovered": self.names.over,
            "menu": self.names.menu,
            "renaming": typing.map(|r| serde_json::json!({ "workspace": r.village, "text": r.input.text })),
            "at": self.villages.villages().iter().filter_map(|v| {
                let at = self.name_on_screen(v.number)?;
                Some((v.number.to_string(), serde_json::json!([at.x, at.y])))
            }).collect::<serde_json::Map<_, _>>(),
        })
    }
}
