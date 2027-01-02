//! The app drawer: the orb leaves its corner, widens into a search box, and unfolds every app under it.

use spatil_find::Kind;
use spatil_hud::canvas::Canvas;
use spatil_hud::render::HudRenderer;
use spatil_hud::text;
use spatil_hud::menu::MenuNode;
use spatil_hud::tone::{Edge, Tone, paint};
use spatil_hud::widgets::{InputKey, TextInput, chosen as chosen_plate, divider, held, section_label};
use spatil_hud::size::{self, corner, pad};
use spatil_hud::time;

use crate::{Next, Shell, Theme};
use crate::flight::{self, Crossing, Pose, Stand, appeared_by, mix};
use crate::finds::{SCREEN_ICON, self, DrawerWindow, DrawerWorkspace, Finds, Picture, Row, Target};
use crate::geom::Point;
use crate::system::Request;
use crate::timer::{TimerRow, TimerRuntime};
use crate::tuck::Tucked;

const WIDTH: f32 = 640.0;
const BOX: f32 = 64.0;
const LIST: f32 = 430.0;
/// Between the drawer and the edges of a small screen.
const EDGE: f32 = pad::EDGE;
/// How far down the screen it opens, as a share of its height.
const DOWN: f32 = 0.14;

const PAD: f32 = pad::CARD;
const TEXT_X: f32 = 68.0;
const TEXT_SIZE: f32 = 18.0;
const GAP: f32 = 4.0;
const CELL_LEAST: f32 = 92.0;
const CELL_H: f32 = 108.0;
const ICON: f32 = 52.0;
const HEADING: f32 = 34.0;
const ROW: f32 = 56.0;
const ROW_ICON: f32 = 38.0;
const GLYPH: f32 = 20.0;
const PLATE_RADIUS: f32 = corner::PLATE;
/// Under the last row, so a list scrolled to its end looks finished.
const LAST: f32 = 24.0;
/// How fast a scrolled list follows, per second.
const SCROLLS: f32 = 22.0;
/// How far a notch of the wheel scrolls.
const NOTCH: f32 = 84.0;
/// The mouse has to move this far before it chooses, and a finger before it scrolls.
const MOVES: f64 = 4.0;
const DRAGS: f64 = 8.0;
/// A finger held this long on an app opens its menu, as a right click does.
const HELD_MS: f64 = 500.0;
const LONGEST: usize = 120;
/// How far an item rises as it appears, and how many appear one after another.
const RISES: f32 = 14.0;
const STAGGERED: usize = 14;

/// What the menu of an app in the drawer goes by.
pub(crate) const PIN_MENU: &str = "shell:pin";

const CHOSEN: Tone = Tone::Key;
const TILE: Tone = Tone::Round;

/// An app as the drawer shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DrawerApp {
    pub id: String,
    pub name: String,
    /// What kind of app it is, such as "Web Browser".
    pub kind: String,
    /// Other words it can be found by.
    pub keywords: Vec<String>,
}

/// Where an app is shown. The same app can be both pinned and in the list of all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shelf {
    Pinned,
    All,
    Found,
}

impl Shelf {
    fn name(self) -> &'static str {
        match self {
            Shelf::Pinned => "pinned",
            Shelf::All => "all",
            Shelf::Found => "found",
        }
    }
}

/// A key for the open drawer that isn't text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerKey {
    Up,
    Down,
    Left,
    Right,
    Next,
    Previous,
    PageUp,
    PageDown,
    Home,
    End,
    Backspace,
    Delete,
    Enter,
    Escape,
}

/// A button or a finger that went down in the open drawer and hasn't come up.
struct Pressed {
    at: Point,
    app: Option<(Shelf, usize)>,
    since_ms: f64,
    finger: bool,
    /// The finger scrolls, from where the list was.
    drags: bool,
    scroll: f32,
}

/// Something in the list, placed from the list's own top left corner.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    Heading(&'static str),
    App { shelf: Shelf, app: usize },
    /// The one at this place among what was found.
    Row(usize),
    Nothing,
}

#[derive(Default)]
pub struct DrawerRuntime {
    /// 0 in the orb's corner, 1 open. Everything that moves follows it.
    clock: f32,
    /// It fades in where it belongs, and nothing flies there.
    fades: bool,
    open: bool,
    apps: Vec<DrawerApp>,
    finds: Finds,
    kinds: Vec<Kind>,
    forgiving: bool,
    /// The apps have been read, if there are any.
    known: bool,
    /// By id, also of apps that aren't there now.
    pins: Vec<String>,
    /// Indexes into `apps`.
    pinned: Vec<usize>,
    /// What the typed text finds, best first.
    found: Vec<Target>,
    input: TextInput,
    /// What Enter picks: its shelf and its place on it.
    chosen: Option<(Shelf, usize)>,
    scroll: f32,
    scrolls_to: f32,
    /// How tall the list is, on its way to what it holds.
    list: f32,
    pressed: Option<Pressed>,
    /// Where the mouse was when a key was last used. It chooses nothing until it has left.
    left_at: Option<Point>,
    crossing: Option<Crossing>,
    pose: Option<Pose>,
}

/// How far item `index` of the list has appeared.
fn appeared(clock: f32, index: usize) -> f32 {
    let later = index.min(STAGGERED) as f32 * 0.012;
    appeared_by(clock, 0.66 + later, 0.84 + later)
}

/// The drawer in `zone` with a full list. Its box stays there however little the list holds.
fn open_rect(zone: [f32; 4]) -> [f32; 4] {
    let width = WIDTH.min(zone[2] - 2.0 * EDGE).max(BOX);
    let top = (zone[3] * DOWN).min(zone[3] - BOX - LIST - 2.0 * EDGE - 2.0).max(EDGE);
    let list = LIST.min(zone[3] - top - BOX - EDGE).max(0.0);
    [zone[0] + (zone[2] - width) * 0.5, zone[1] + top, width, BOX + list].map(f32::round)
}

fn stand(zone: [f32; 4]) -> Stand {
    let [x, y, width, _] = open_rect(zone);
    Stand { head: [x, y, width, BOX], orb: [34.0, BOX * 0.5] }
}

impl DrawerRuntime {
    /// It is on screen, or on its way.
    pub fn out(&self) -> bool {
        self.open || self.clock > 0.0
    }

    /// The orb has left its own monitor for the drawer's.
    pub fn crossed(&self) -> bool {
        self.crossing.is_some() && flight::crossed(self.clock, self.fades)
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn has_apps(&self) -> bool {
        !self.apps.is_empty()
    }

    /// The orb is the drawer's now, so nothing else hangs off it.
    pub(crate) fn flown(&self) -> bool {
        self.clock > 0.0
    }

    /// How far a small orb has grown back into itself.
    pub(crate) fn gathered(&self) -> f32 {
        flight::gathered(self.clock, self.fades)
    }

    /// Room for the list in `zone`, and how much of it what it holds takes.
    fn list_in(&self, zone: [f32; 4]) -> (f32, f32) {
        let [_, _, width, height] = open_rect(zone);
        let room = height - BOX;
        (room, self.items(width).1.min(room))
    }

    /// The bottom edge glides to the last row of what was found.
    fn tick_list(&mut self, dt: f32, zone: [f32; 4], still: bool) -> bool {
        let to = self.list_in(zone).1;
        let there = still || self.clock <= 0.0 || (to - self.list).abs() < 0.5;
        self.list = if there { to } else { mix(to, self.list, (-time::GLIDES * dt).exp()) };
        self.scrolls_to = self.scrolls_to.clamp(0.0, self.furthest(zone));
        let far = self.scrolls_to - self.scroll;
        self.scroll = if still || far.abs() < 0.5 { self.scrolls_to } else { mix(self.scrolls_to, self.scroll, (-SCROLLS * dt).exp()) };
        self.list != to || self.scroll != self.scrolls_to
    }

    /// The button or the finger is down on it, and doesn't scroll.
    fn holds(&self, app: (Shelf, usize)) -> bool {
        self.pressed.as_ref().is_some_and(|pressed| pressed.app == Some(app) && !pressed.drags)
    }

    /// How far the list can be scrolled.
    fn furthest(&self, zone: [f32; 4]) -> f32 {
        let [_, _, width, _] = open_rect(zone);
        (self.items(width).1 - self.list_in(zone).0).max(0.0)
    }

    /// Everything in the list that can be picked: its shelf, its place on that and its rect.
    fn places(&self, width: f32) -> Vec<((Shelf, usize), [f32; 4])> {
        let mut out: Vec<((Shelf, usize), [f32; 4])> = Vec::new();
        for (item, rect) in self.items(width).0 {
            let at = match item {
                Item::App { shelf, .. } => (shelf, out.last().filter(|((last, _), _)| *last == shelf).map_or(0, |((_, place), _)| place + 1)),
                Item::Row(place) => (Shelf::Found, place),
                Item::Heading(_) | Item::Nothing => continue,
            };
            out.push((at, rect));
        }
        out
    }

    fn app_at(&self, (shelf, place): (Shelf, usize)) -> Option<&DrawerApp> {
        match shelf {
            Shelf::Pinned => self.apps.get(*self.pinned.get(place)?),
            Shelf::All => self.apps.get(place),
            Shelf::Found => match self.found.get(place)? {
                Target::App(id) => self.apps.iter().find(|app| app.id == *id),
                _ => None,
            },
        }
    }

    fn target_at(&self, at: (Shelf, usize)) -> Option<Target> {
        match at {
            (Shelf::Found, place) => self.found.get(place).cloned(),
            _ => self.app_at(at).map(|app| Target::App(app.id.clone())),
        }
    }

    fn searching(&self) -> bool {
        !self.input.text.trim().is_empty()
    }

    fn find(&mut self, timer: &TimerRuntime) {
        self.found = self.finds.ask(&self.input.text, &self.kinds, self.forgiving, timer);
    }

    /// The text changed: what fits, the best chosen.
    fn search(&mut self, timer: &TimerRuntime) {
        self.find(timer);
        self.chosen = self.found.first().map(|_| (Shelf::Found, 0));
        (self.scroll, self.scrolls_to) = (0.0, 0.0);
    }

    fn find_pinned(&mut self) {
        self.pinned = self.pins.iter().filter_map(|id| self.apps.iter().position(|app| app.id == *id)).collect();
    }

    /// Changes what there is, keeping the choice on what it was on.
    fn keeping_choice(&mut self, timer: &TimerRuntime, change: impl FnOnce(&mut Self)) {
        let was = self.chosen.and_then(|at| Some((at.0, self.target_at(at)?)));
        change(self);
        self.find_pinned();
        self.find(timer);
        let chosen = was.and_then(|(shelf, target)| {
            let count = match shelf {
                Shelf::Pinned => self.pinned.len(),
                Shelf::All => self.apps.len(),
                Shelf::Found => self.found.len(),
            };
            (0..count).map(|place| (shelf, place)).find(|at| self.target_at(*at).as_ref() == Some(&target))
        });
        self.chosen = chosen.or_else(|| self.found.first().map(|_| (Shelf::Found, 0)));
    }

    /// The list moves until the chosen app is in sight, with its heading if it is in the first row.
    fn show_chosen(&mut self, zone: [f32; 4]) {
        let [_, _, width, _] = open_rect(zone);
        let Some((_, rect)) = self.places(width).into_iter().find(|(at, _)| Some(*at) == self.chosen) else { return };
        let room = self.list_in(zone).0;
        let first = if rect[1] <= HEADING + GAP { 0.0 } else { rect[1] - GAP };
        self.scrolls_to = self.scrolls_to.clamp((rect[1] + rect[3] + GAP * 2.0 - room).min(first), first);
    }

    /// Moves the choice one app that way.
    fn step(&mut self, key: DrawerKey, width: f32) {
        let places = self.places(width);
        let now = self.chosen.and_then(|chosen| places.iter().position(|(at, _)| *at == chosen));
        let Some(now) = now else {
            self.chosen = places.first().map(|(at, _)| *at);
            return;
        };
        let to = match key {
            DrawerKey::Next | DrawerKey::Right => Some(now + 1),
            DrawerKey::Previous | DrawerKey::Left => now.checked_sub(1),
            _ => next_row(&places, now, key == DrawerKey::Down),
        };
        if let Some((at, _)) = to.and_then(|to| places.get(to)) {
            self.chosen = Some(*at);
        }
    }

    /// Nothing typed or chosen is left.
    fn forget(&mut self) {
        self.input = TextInput::default();
        self.found.clear();
        (self.chosen, self.pressed, self.left_at) = (None, None, None);
        (self.scroll, self.scrolls_to) = (0.0, 0.0);
    }

    /// True: it still moves.
    pub(crate) fn tick(&mut self, dt: f32, theme: &Theme, zone: [f32; 4], waits: bool) -> bool {
        let (still, opens_s) = (theme.still, theme.drawer_s);
        self.fades = theme.fades;
        self.forgiving = theme.forgive_typos;
        if self.kinds != theme.finds {
            self.kinds.clone_from(&theme.finds);
        }
        let glides = self.tick_list(dt, zone, theme.fades);
        let target = self.open as u8 as f32;
        self.clock = flight::tick(self.clock, self.open, dt, still, opens_s, waits);
        if !self.out() {
            self.forget();
            self.crossing = None;
        }
        self.clock != target || self.out() && glides
    }

    /// What the list holds in a drawer this wide, and how tall it is.
    fn items(&self, width: f32) -> (Vec<(Item, [f32; 4])>, f32) {
        let room = width - 2.0 * PAD;
        let mut items = Vec::new();
        if self.searching() {
            if self.found.is_empty() && self.known {
                items.push((Item::Nothing, [PAD, GAP, room, ROW]));
            }
            for i in 0..self.found.len() {
                items.push((Item::Row(i), [PAD, GAP + ROW * i as f32, room, ROW]));
            }
            let rows = items.len() as f32;
            return (items, GAP + ROW * rows + GAP * 2.0);
        }
        let columns = ((room + GAP) / (CELL_LEAST + GAP)).floor().max(1.0);
        let cell = (room - GAP * (columns - 1.0)) / columns;
        let mut y = 0.0;
        let all: Vec<usize> = (0..self.apps.len()).collect();
        for (shelf, title, apps) in [(Shelf::Pinned, "Pinned", &self.pinned), (Shelf::All, "All apps", &all)] {
            if apps.is_empty() {
                continue;
            }
            items.push((Item::Heading(title), [PAD, y, room, HEADING]));
            y += HEADING;
            for (i, app) in apps.iter().enumerate() {
                let (column, row) = (i % columns as usize, i / columns as usize);
                let rect = [PAD + (cell + GAP) * column as f32, y + (CELL_H + GAP) * row as f32, cell, CELL_H];
                items.push((Item::App { shelf, app: *app }, rect));
            }
            y += (CELL_H + GAP) * apps.len().div_ceil(columns as usize) as f32;
        }
        (items, y - GAP + LAST)
    }
}

/// The app nearest to the one at `from` in the row under or above it.
fn next_row(places: &[((Shelf, usize), [f32; 4])], from: usize, down: bool) -> Option<usize> {
    let here = places[from].1;
    let beyond = |rect: &[f32; 4]| if down { rect[1] > here[1] + 1.0 } else { rect[1] < here[1] - 1.0 };
    let far = |rect: &[f32; 4]| ((rect[1] - here[1]).abs(), (rect[0] - here[0]).abs());
    let rows = places.iter().enumerate().filter(|(_, (_, rect))| beyond(rect));
    rows.min_by(|(_, (_, a)), (_, (_, b))| far(a).partial_cmp(&far(b)).unwrap_or(std::cmp::Ordering::Equal)).map(|(i, _)| i)
}

/// The texture an app's icon is kept under. Each shelf has its own, as a texture is drawn in one
/// place a frame.
pub fn icon_key(shelf: Shelf, id: &str) -> String {
    format!("app:{}:{id}", shelf.name())
}

pub fn icon_size(shelf: Shelf) -> f32 {
    if shelf == Shelf::Found { ROW_ICON } else { ICON }
}

impl Shell {
    /// `crossing` when it opens on another monitor than the orb's.
    pub fn open_drawer(&mut self, crossing: Option<Crossing>) {
        if self.drawer.open {
            return;
        }
        self.close_orb();
        self.close_menu();
        self.drawer.forget();
        self.drawer.open = true;
        self.close_timer();
        self.drawer.left_at = Some(self.pointer);
        if self.drawer.clock <= 0.0 {
            self.drawer.crossing = crossing;
        }
    }

    pub fn close_drawer(&mut self) {
        if std::mem::take(&mut self.drawer.open) {
            self.drawer.pressed = None;
            self.close_menu();
        }
    }

    /// It is gone at once, with what was typed.
    pub fn drop_drawer(&mut self) {
        self.close_drawer();
        (self.drawer.clock, self.drawer.crossing, self.drawer.pose) = (0.0, None, None);
        self.drawer.forget();
    }

    /// Every app there is, by name.
    pub fn set_apps(&mut self, apps: Vec<DrawerApp>) {
        self.drawer.keeping_choice(&self.timer, |drawer| {
            drawer.finds.put_apps(&apps);
            (drawer.apps, drawer.known) = (apps, true);
        });
    }

    /// What is open now, for the search.
    pub fn set_open(&mut self, windows: Vec<DrawerWindow>, workspaces: Vec<DrawerWorkspace>) {
        let sharing = self.privacy_shown().iter().any(|row| row.icon == SCREEN_ICON);
        let now = crate::finds::Now { sharing, recording: self.recording.is_some(), power: self.battery_name() };
        if self.drawer.finds.put_open(windows, workspaces, &self.sources, now) {
            self.drawer.keeping_choice(&self.timer, |_| {});
        }
    }

    /// How much each app was picked, by id: among those that fit as well, the most first.
    pub fn set_habits(&mut self, habits: Vec<(String, f32)>) {
        self.drawer.keeping_choice(&self.timer, |drawer| drawer.finds.put_habits(habits, &drawer.apps));
    }

    pub fn set_pins(&mut self, pins: Vec<String>) {
        self.drawer.keeping_choice(&self.timer, |drawer| drawer.pins = pins);
    }

    /// Lights an app in the list of all, as pointing at it does.
    pub fn choose_app(&mut self, id: &str) {
        self.drawer.chosen = self.drawer.apps.iter().position(|app| app.id == id).map(|place| (Shelf::All, place));
    }

    pub fn drawer_text(&mut self, text: &str) {
        let room = LONGEST.saturating_sub(self.drawer.input.text.chars().count());
        let text: String = text.chars().take(room).collect();
        if text.is_empty() || self.drawer.input.text.is_empty() && text.trim().is_empty() {
            return;
        }
        self.drawer.left_at = Some(self.pointer);
        self.drawer.input.insert(&text);
        self.drawer.search(&self.timer);
    }

    pub fn drawer_key(&mut self, key: DrawerKey) {
        let zone = self.zone.to_f32();
        let width = open_rect(zone)[2];
        let page = self.drawer.list_in(zone).0 - CELL_H * 0.5;
        let typed = !self.drawer.input.text.is_empty();
        self.drawer.left_at = Some(self.pointer);
        let edits = match key {
            DrawerKey::Backspace => Some(InputKey::Backspace),
            DrawerKey::Delete => Some(InputKey::Delete),
            DrawerKey::Left if typed => Some(InputKey::Left),
            DrawerKey::Right if typed => Some(InputKey::Right),
            DrawerKey::Home if typed => Some(InputKey::Home),
            DrawerKey::End if typed => Some(InputKey::End),
            _ => None,
        };
        if let Some(edit) = edits {
            let before = self.drawer.input.text.clone();
            self.drawer.input.key(edit);
            if self.drawer.input.text != before {
                self.drawer.search(&self.timer);
            }
            return;
        }
        match key {
            DrawerKey::Escape => self.close_drawer(),
            DrawerKey::Enter => {
                if let Some(chosen) = self.drawer.chosen {
                    self.pick(chosen);
                }
            }
            DrawerKey::PageUp => self.drawer.scrolls_to -= page,
            DrawerKey::PageDown => self.drawer.scrolls_to += page,
            DrawerKey::Home | DrawerKey::End => {
                let places = self.drawer.places(width);
                let at = if key == DrawerKey::Home { places.first() } else { places.last() };
                self.drawer.chosen = at.map(|(at, _)| *at);
                self.drawer.show_chosen(zone);
            }
            _ => {
                self.drawer.step(key, width);
                self.drawer.show_chosen(zone);
            }
        }
        self.drawer.scrolls_to = self.drawer.scrolls_to.clamp(0.0, self.drawer.furthest(zone));
    }

    /// Does what the row or app at `at` is for, and the drawer goes.
    fn pick(&mut self, at: (Shelf, usize)) {
        let Some(target) = self.drawer.target_at(at) else { return };
        match target {
            Target::App(id) => {
                let icon = self.app_rect(at).map(|rect| icon_rect(at.0, rect));
                self.ask(Request::OpenApp { id, shelf: at.0, icon });
            }
            Target::Window(id) => self.ask(Request::GoToWindow(id)),
            Target::Workspace(number) => self.ask(Request::GoToWorkspace(number)),
            Target::Panel(panel) => self.ask(Request::OpenPanel(panel)),
            Target::StopSharing => self.ask(Request::StopSharing),
            Target::Record => self.ask(Request::OpenRecording),
            Target::StopRecording => self.ask(Request::StopRecording),
            Target::Timer(TimerRow::How { .. }) => return self.type_timer(),
            Target::Timer(row) => self.pick_timer(row),
        }
        self.close_drawer();
    }

    /// The word is typed for you, and how long comes next.
    fn type_timer(&mut self) {
        if self.drawer.input.text.split_whitespace().nth(1).is_none() {
            self.drawer.input = TextInput::default();
            self.drawer.input.insert("timer ");
            self.drawer.search(&self.timer);
        }
    }

    /// Where an app of the list is on the screen, if it is in sight.
    fn app_rect(&self, at: (Shelf, usize)) -> Option<[f32; 4]> {
        let [x, y, width, height] = self.drawer.pose?.card;
        let (_, [left, top, w, h]) = self.drawer.places(width).into_iter().find(|(place, _)| *place == at)?;
        let rect = [x + left, y + BOX + top - self.drawer.scroll, w, h];
        (rect[1] < y + height && rect[1] + h > y + BOX).then_some(rect)
    }

    /// The app at `point` on the screen.
    fn app_under(&self, point: Point) -> Option<(Shelf, usize)> {
        let [x, y, width, height] = self.drawer.pose?.card;
        let (px, py) = (point.x as f32, point.y as f32);
        if px < x || px >= x + width || py < y + BOX || py >= y + height {
            return None;
        }
        let at = [px - x, py - y - BOX + self.drawer.scroll];
        let within = |r: &[f32; 4]| at[0] >= r[0] && at[0] < r[0] + r[2] && at[1] >= r[1] && at[1] < r[1] + r[3];
        self.drawer.places(width).into_iter().find(|(_, rect)| within(rect)).map(|(place, _)| place)
    }

    /// A button or a finger down in or outside the open drawer. `second` is the right button.
    pub fn drawer_press(&mut self, point: Point, second: bool, finger: bool) {
        let inside = self.drawer.pose.is_some_and(|pose| {
            let [x, y, w, h] = pose.card;
            pose.shown > 0.0 && (x..x + w).contains(&(point.x as f32)) && (y..y + h).contains(&(point.y as f32))
        });
        if !inside {
            return self.close_drawer();
        }
        let app = self.app_under(point);
        if let Some(app) = app {
            self.drawer.chosen = Some(app);
        }
        if second {
            return self.open_pin_menu(app, point);
        }
        let (since_ms, scroll) = (self.now_ms, self.drawer.scroll);
        self.drawer.pressed = Some(Pressed { at: point, app, since_ms, finger, drags: false, scroll });
    }

    /// The mouse or the pressing finger moved.
    pub(crate) fn drawer_motion(&mut self, point: Point) {
        if let Some(pressed) = self.drawer.pressed.as_mut().filter(|p| p.finger) {
            let (dx, dy) = (point.x - pressed.at.x, point.y - pressed.at.y);
            pressed.drags |= dx.hypot(dy) > DRAGS;
            if pressed.drags {
                self.drawer.scrolls_to = pressed.scroll - dy as f32;
                self.drawer.scrolls_to = self.drawer.scrolls_to.clamp(0.0, self.drawer.furthest(self.zone.to_f32()));
                self.drawer.scroll = self.drawer.scrolls_to;
            }
            return;
        }
        if self.drawer.left_at.is_some_and(|at| (point.x - at.x).hypot(point.y - at.y) <= MOVES) {
            return;
        }
        self.drawer.left_at = None;
        if let Some(app) = self.app_under(point) {
            self.drawer.chosen = Some(app);
        }
    }

    /// A button or finger came up; true if it went down in the drawer.
    pub fn drawer_release(&mut self, point: Point) -> bool {
        let Some(pressed) = self.drawer.pressed.take() else { return false };
        if let Some(app) = pressed.app.filter(|app| !pressed.drags && self.app_under(point) == Some(*app)) {
            self.pick(app);
        }
        true
    }

    /// Scrolls the list by wheel notches, or by a finger's pixels.
    pub fn drawer_scroll(&mut self, notches: f32, pixels: f32) {
        self.drawer.scrolls_to += notches * NOTCH + pixels;
        self.drawer.scrolls_to = self.drawer.scrolls_to.clamp(0.0, self.drawer.furthest(self.zone.to_f32()));
        if pixels != 0.0 {
            self.drawer.scroll = self.drawer.scrolls_to;
        }
    }

    fn open_pin_menu(&mut self, app: Option<(Shelf, usize)>, at: Point) {
        let Some(app) = app.and_then(|at| self.drawer.app_at(at)) else { return };
        let label = if self.drawer.pins.contains(&app.id) { "Unpin" } else { "Pin" };
        let row = MenuNode { label: label.to_string(), ..MenuNode::default() };
        let root = MenuNode { children: vec![row], submenu: true, ..MenuNode::default() };
        let (key, anchor) = (app.id.clone(), [at.x as f32, at.y as f32, 1.0, 1.0]);
        self.open_menu(key, PIN_MENU.to_string(), String::new(), root, anchor);
    }

    /// Pins the app `id` after the others, or takes it off.
    pub(crate) fn toggle_pin(&mut self, id: &str) {
        let mut pins = self.drawer.pins.clone();
        match pins.iter().position(|pin| pin == id) {
            Some(at) => {
                pins.remove(at);
            }
            None => pins.push(id.to_string()),
        }
        self.set_pins(pins.clone());
        self.ask(Request::Pins(pins));
    }

    pub(crate) fn tick_drawer(&mut self, dt: f32) -> Next {
        let waits = self.orb.open_value() > 0.05;
        let moves = self.drawer.tick(dt, &self.theme, self.zone.to_f32(), waits);
        let held = |p: &&Pressed| p.finger && !p.drags && self.now_ms - p.since_ms >= HELD_MS;
        if let Some((app, at)) = self.drawer.pressed.as_ref().filter(held).map(|p| (p.app, p.at)) {
            self.drawer.pressed = None;
            self.open_pin_menu(app, at);
        }
        let holds = self.drawer.pressed.as_ref().filter(|p| p.finger && !p.drags).map(|p| p.since_ms + HELD_MS);
        Next::moving(moves).or(Next::at(holds))
    }

    /// The drawer without a word of what is in it.
    pub fn drawer_report(&self) -> serde_json::Value {
        let drawer = &self.drawer;
        serde_json::json!({
            "open": drawer.open,
            "clock": drawer.clock,
            "card": drawer.pose.filter(|pose| pose.shown > 0.0).map(|pose| pose.card),
            "apps": drawer.apps.len(),
            "pinned": drawer.pinned.len(),
            "known": drawer.known,
        })
    }

    /// What was typed and what is chosen, for tests.
    pub fn drawer_contents(&self) -> serde_json::Value {
        let drawer = &self.drawer;
        let width = drawer.pose.map_or(WIDTH, |pose| pose.card[2]);
        let row = |at: (Shelf, usize)| {
            let app = drawer.app_at(at);
            let mut row = serde_json::json!({ "shelf": at.0.name(), "id": app.map(|a| &a.id), "name": app.map(|a| &a.name), "rect": self.app_rect(at) });
            if let Some(found) = drawer.found.get(at.1).filter(|_| at.0 == Shelf::Found)
                && let Some(said) = drawer.finds.row(found, &drawer.apps, &self.timer)
            {
                row["to"] = finds::name_of(found).into();
                (row["name"], row["does"], row["kind"]) = (said.name.into(), said.does.into(), said.kind.into());
            }
            row
        };
        serde_json::json!({
            "text": drawer.input.text,
            "chosen": drawer.chosen.map(row),
            "rows": drawer.places(width).into_iter().map(|(at, _)| row(at)).collect::<Vec<_>>(),
            "scroll": drawer.scroll,
        })
    }

    /// How dark the drawer's monitor is behind it.
    pub fn drawer_dim(&self) -> f32 {
        self.theme.drawer_dim * self.orb_flown()
    }

    /// How far the drawer has taken the orb from its corner.
    pub(crate) fn orb_flown(&self) -> f32 {
        self.drawer.pose.map_or(0.0, |pose| pose.fly)
    }

    pub(crate) fn pose_drawer(&mut self, home: Tucked) -> Tucked {
        let zone = self.zone.to_f32();
        let (home, leaves) = self.leaving(home, self.drawer.out(), self.drawer.gathered());
        let (clock, list, crossing) = (self.drawer.clock, self.drawer.list, self.drawer.crossing);
        let fades = self.drawer.fades;
        self.drawer.pose = self.drawer.out().then(|| flight::pose(clock, leaves, home, stand(zone), list, crossing, fades));
        self.drawer.pose.map_or(home, |pose| pose.orb)
    }

    /// Lays the drawer's surface under the orb and draws what is on it.
    pub(crate) fn draw_drawer(&mut self, hud: &mut HudRenderer) {
        let Some(pose) = self.drawer.pose else { return };
        if pose.shown <= 0.0 {
            return;
        }
        if let Some(frame) = self.frame.as_mut() {
            (frame.card, frame.card_radius) = (pose.card, pose.radius);
            frame.surface_alpha = pose.shown;
            frame.shadow = [0.6 * pose.shown, 24.0, 60.0];
        }
        let mut canvas = Canvas::new(&self.theme.font, self.hud_log.enabled());
        self.draw_box(&mut canvas, pose);
        self.draw_list(&mut canvas, hud, pose);
        self.commit_canvas(hud, canvas);
    }

    fn draw_box(&self, c: &mut Canvas, pose: Pose) {
        let [x, y, width, _] = pose.card;
        let input = &self.drawer.input;
        c.alpha = pose.text;
        let (x, room) = (x + TEXT_X, width - TEXT_X - PAD);
        let (height, _) = text::css_box(&c.font, TEXT_SIZE, 400);
        let top = y + ((BOX - height) * 0.5).round();
        let before: String = input.text.chars().take(input.cursor()).collect();
        let caret = c.measure(&before, TEXT_SIZE, 400, 0.0);
        c.begin_clip([x - 1.0, y, room + 1.0, BOX]);
        if input.text.is_empty() {
            c.text("drawer.hint", finds::hint(&self.drawer.kinds), x + 3.0, top, TEXT_SIZE, 400, 0.0, Tone::Quiet.rgba());
        } else {
            // A long search keeps the caret in sight.
            c.text("drawer.text", &input.text, x - (caret + 2.0 - room).max(0.0), top, TEXT_SIZE, 400, 0.0, Tone::Text.rgba());
        }
        c.caret("drawer.caret", [x + caret.min(room - 2.0), top + 1.0, 1.5, height - 2.0]);
        c.end_clip();
    }

    fn draw_list(&self, c: &mut Canvas, hud: &HudRenderer, pose: Pose) {
        let [x, y, width, height] = pose.card;
        let sight = [x, y + BOX, width, (height - BOX).max(0.0)];
        if sight[3] <= 0.0 {
            return;
        }
        let (items, _) = self.drawer.items(width);
        let scroll = self.drawer.scroll;
        let mut place = 0;
        let mut shelf_now = None;
        c.begin_clip(sight);
        for (index, (item, at)) in items.iter().enumerate() {
            let (shows, rises) = match self.drawer.fades {
                true => (pose.text, 0.0),
                false => (appeared(self.drawer.clock, index), RISES),
            };
            let rect = [x + at[0], sight[1] + at[1] - scroll + (1.0 - shows) * rises, at[2], at[3]];
            if let Item::App { shelf, .. } = item {
                place = if shelf_now == Some(*shelf) { place + 1 } else { 0 };
                shelf_now = Some(*shelf);
            }
            if shows <= 0.0 || rect[1] >= sight[1] + sight[3] || rect[1] + rect[3] <= sight[1] {
                continue;
            }
            c.alpha = shows;
            match item {
                Item::Heading(title) => {
                    section_label(c, &format!("drawer.{title}"), rect[0] + 4.0, rect[1] + 10.0, rect[0] + rect[2] - 4.0, title, true, None);
                }
                Item::Nothing => {
                    let line = format!("Nothing is called \u{201c}{}\u{201d}", self.drawer.input.text.trim());
                    let (line, _) = text::fit(&line, &c.font, size::text::CARD, 400, rect[2] - TEXT_X + PAD);
                    let (h, _) = text::css_box(&c.font, size::text::CARD, 400);
                    c.text("drawer.nothing", &line, x + TEXT_X, rect[1] + (ROW - h) * 0.5, size::text::CARD, 400, 0.0, Tone::Quiet.rgba());
                }
                Item::App { shelf, app } => {
                    let chosen = self.drawer.chosen == Some((*shelf, place));
                    draw_cell(c, hud, rect, *shelf, &self.drawer.apps[*app], chosen);
                    if chosen && self.drawer.holds((*shelf, place)) {
                        held(c, rect, PLATE_RADIUS);
                    }
                }
                Item::Row(place) => {
                    let chosen = self.drawer.chosen == Some((Shelf::Found, *place));
                    if let Some(row) = self.drawer.finds.row(&self.drawer.found[*place], &self.drawer.apps, &self.timer) {
                        draw_row(c, hud, rect, &row, chosen);
                        if chosen && self.drawer.holds((Shelf::Found, *place)) {
                            held(c, rect, PLATE_RADIUS);
                        }
                    }
                }
            }
        }
        c.end_clip();
        if scroll > 0.0 {
            c.alpha = (scroll / 8.0).min(1.0) * pose.text;
            divider(c, "drawer.edge", [x, sight[1], width], Tone::CardLine);
        }
    }
}

/// Where the icon of an app at `rect` is.
fn icon_rect(shelf: Shelf, [x, y, w, _]: [f32; 4]) -> [f32; 4] {
    match shelf {
        Shelf::Found => [x + 12.0, y + (ROW - ROW_ICON) * 0.5, ROW_ICON, ROW_ICON],
        _ => [(x + (w - ICON) * 0.5).round(), y + 10.0, ICON, ICON],
    }
}

/// An app's icon, or its first letter until there is one.
fn draw_icon(c: &mut Canvas, hud: &HudRenderer, rect: [f32; 4], shelf: Shelf, id: Option<&str>, name: &str) {
    let key = icon_key(shelf, id.unwrap_or_default());
    if hud.has_tray_icon(&key) {
        return c.picture(&key, &key, rect);
    }
    c.plate(&key, rect, rect[2] * 0.27, TILE);
    let letter = name.chars().next().map(|l| l.to_uppercase().to_string()).unwrap_or_default();
    spatil_hud::widgets::centred_text(c, &key, &letter, rect, rect[2] * 0.42, 500, Tone::Soft.rgba());
}

/// One of the shell's own icons, on a plate the size of an app's.
fn draw_glyph(c: &mut Canvas, rect: [f32; 4], icon: &str) {
    let inset = (rect[2] - GLYPH) * 0.5;
    c.plate("drawer.plate", rect, rect[2] * 0.27, TILE);
    c.icon_in("drawer.icon", icon, [rect[0] + inset, rect[1] + inset, GLYPH, GLYPH], &[(Tone::Bare, Tone::Text)]);
}

fn draw_cell(c: &mut Canvas, hud: &HudRenderer, rect: [f32; 4], shelf: Shelf, app: &DrawerApp, chosen: bool) {
    const SIZE: f32 = size::text::ROW;
    const LINE: f32 = 16.0;
    let [x, y, w, _] = rect;
    if chosen {
        chosen_plate(c, "drawer.chosen", rect, PLATE_RADIUS, CHOSEN);
    }
    draw_icon(c, hud, icon_rect(shelf, rect), shelf, Some(&app.id), &app.name);
    let ink = paint(if chosen { Tone::Text } else { Tone::Soft });
    for (i, line) in text::wrap(&app.name, &c.font, SIZE, 400, w - 8.0, 2).iter().enumerate() {
        let wide = c.measure(line, SIZE, 400, 0.0);
        c.text("drawer.app", line, (x + (w - wide) * 0.5).round(), y + 67.0 + LINE * i as f32, SIZE, 400, 0.0, ink);
    }
}

fn draw_row(c: &mut Canvas, hud: &HudRenderer, rect: [f32; 4], row: &Row, chosen: bool) {
    let [x, y, w, _] = rect;
    if chosen {
        chosen_plate(c, "drawer.chosen", rect, PLATE_RADIUS, CHOSEN);
    } else {
        c.edge(rect, PLATE_RADIUS, Edge::Plain);
    }
    let at = icon_rect(Shelf::Found, rect);
    match row.picture {
        Picture::App(id, name) => draw_icon(c, hud, at, Shelf::Found, id, name),
        Picture::Icon(icon) => draw_glyph(c, at, icon),
    }
    let (left, right) = (x + 12.0 + ROW_ICON + 14.0, x + w - 14.0);
    let (kind, wide) = text::fit(&row.kind, &c.font, size::text::ROW, 400, w * 0.35);
    let (h, _) = text::css_box(&c.font, size::text::ROW, 400);
    c.text("drawer.kind", &kind, right - wide, y + (ROW - h) * 0.5, size::text::ROW, 400, 0.0, Tone::Quiet.rgba());
    let (name, _) = text::fit(&row.name, &c.font, size::text::CARD, 500, right - wide - 14.0 - left);
    c.text("drawer.name", &name, left, y + 9.0, size::text::CARD, 500, 0.0, Tone::Text.rgba());
    let (does, _) = text::fit(&row.does, &c.font, size::text::ROW, 400, right - wide - 14.0 - left);
    c.text("drawer.does", &does, left, y + 30.0, size::text::ROW, 400, 0.0, Tone::Quiet.rgba());
}

#[cfg(test)]
#[path = "tests/drawer.rs"]
mod tests;
