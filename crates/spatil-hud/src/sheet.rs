//! One page with every widget in every state it has, to judge a design by.

use crate::canvas::Canvas;
use crate::menu::{MenuNode, MenuRuntime, Toggle};
use crate::size::{corner, height, pad, text, width};
use crate::tone::{Edge, Look, Tone};
use crate::widgets::{self, Button, Keys, Overlay, Rect, Sign, Step, Style, TextInput, TwoLines};

pub const WIDTH: f32 = 1320.0;
const LEFT: f32 = 32.0;
/// Where the first state begins, and how far apart they are.
const STATES: f32 = 212.0;
const COLUMN: f32 = 180.0;
/// How wide what fills its column is.
const WIDE: f32 = 148.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Resting,
    Pointer,
    Pressed,
    Chosen,
    Off,
    Keys,
}

impl State {
    const ALL: [(Self, &str); 6] = [
        (Self::Resting, "Resting"),
        (Self::Pointer, "Under the pointer"),
        (Self::Pressed, "Pressed"),
        (Self::Chosen, "Chosen, or on"),
        (Self::Off, "Off"),
        (Self::Keys, "With the keys on it"),
    ];

    /// Whether it is under the pointer, for what looks different only then.
    fn hover(self) -> Option<bool> {
        match self {
            Self::Resting | Self::Keys => Some(false),
            Self::Pointer | Self::Pressed => Some(true),
            _ => None,
        }
    }
}

/// Where the ring goes, for a widget that has this state.
type Ring = Option<(Rect, f32)>;
type Cell<'a> = &'a dyn Fn(&mut Canvas, &str, [f32; 2], State) -> Ring;

/// Draws the page, and returns how tall it is.
pub fn draw(c: &mut Canvas) -> f32 {
    c.text("sheet.title", "Every widget, in every state it has", LEFT, 26.0, 20.0, 600, 0.0, Tone::Text.rgba());
    let contrast = if Look::worn().more { "More contrast" } else { "Normal contrast" };
    let about = format!("{contrast}. A dash: it has no look of its own for that.");
    c.text("sheet.about", &about, LEFT, 54.0, text::NORMAL, 400, 0.0, Tone::Quiet.rgba());
    for (i, (_, name)) in State::ALL.iter().enumerate() {
        c.text(&format!("sheet.state.{i}"), name, STATES + COLUMN * i as f32, 92.0, text::SMALL, 600, 0.0, Tone::Soft.rgba());
    }
    let mut y = 120.0;
    for (title, rows) in with_states() {
        y = section(c, title, y);
        for (name, height, cell) in rows {
            line(c, name, y, height, cell);
            y += height + 18.0;
        }
        y += 8.0;
    }
    without_states(c, y)
}

fn section(c: &mut Canvas, title: &str, y: f32) -> f32 {
    widgets::section_label(c, &format!("sheet.{title}"), LEFT, y, WIDTH - LEFT, title, true, None);
    y + 28.0
}

fn named(c: &mut Canvas, name: &str, x: f32, y: f32, height: f32) {
    let (h, _) = crate::text::css_box(&c.font, text::ROW, 400);
    c.text(&format!("sheet.name.{name}"), name, x, y + (height - h) * 0.5, text::ROW, 400, 0.0, Tone::Soft.rgba());
}

fn line(c: &mut Canvas, name: &str, y: f32, height: f32, cell: Cell) {
    named(c, name, LEFT, y, height);
    for (i, (state, _)) in State::ALL.into_iter().enumerate() {
        let (id, x) = (format!("{name}.{state:?}"), STATES + COLUMN * i as f32);
        match cell(c, &id, [x, y], state) {
            Some((rect, radius)) if state == State::Keys => widgets::focus_ring(c, rect, radius),
            Some((rect, radius)) if state == State::Pressed => widgets::held(c, rect, radius),
            Some(_) => {}
            None => {
                let (h, _) = crate::text::css_box(&c.font, text::ROW, 400);
                c.text(&format!("{id}.none"), "\u{2013}", x, y + (height - h) * 0.5, text::ROW, 400, 0.0, Tone::Off.rgba());
            }
        }
    }
}

type Rows = Vec<(&'static str, f32, Cell<'static>)>;

fn with_states() -> Vec<(&'static str, Rows)> {
    vec![
        ("Buttons", vec![
            ("Button", height::BUTTON, &|c, id, at, state| button(c, id, at, state, height::BUTTON, Button::new(Style::Secondary, "Disconnect"))),
            ("Accent", height::BUTTON, &|c, id, at, state| button(c, id, at, state, height::BUTTON, Button::new(Style::Accent, "Connect"))),
            ("The main one, small", height::BUTTON, &|c, id, at, state| button(c, id, at, state, height::BUTTON, Button::new(Style::Primary, "Restart").weight(600))),
            ("The main one, large", height::CARD_BUTTON, &|c, id, at, state| {
                // While there is nothing to take, it waits.
                let style = if state == State::Off { Style::Waits } else { Style::Primary };
                button(c, id, at, state, height::CARD_BUTTON, Button::card(style, "Take it").weight(600))
            }),
            ("On a card that asks", height::CARD_BUTTON, &|c, id, at, state| button(c, id, at, state, height::CARD_BUTTON, Button::card(Style::Secondary, "Don't allow"))),
            ("In a banner", height::BANNER_BUTTON, &|c, id, at, state| button(c, id, at, state, height::BANNER_BUTTON, Button::banner(Style::Secondary, "Save power"))),
            ("On a question", height::BUTTON, &|c, id, at, state| button(c, id, at, state, height::BUTTON, Button::new(Style::Icon(Some(Tone::Raised)), "Cancel"))),
            ("Quiet", height::BUTTON, &|c, id, at, state| button(c, id, at, state, height::BUTTON, Button::new(Style::Icon(Some(Tone::Plate)), "Bring here"))),
            ("Only words", height::WORDS, &|c, id, at, state| button(c, id, at, state, height::WORDS, Button::words("Network settings"))),
            ("With an icon", 32.0, &|c, id, at, state| icon_button(c, id, at, state, Some(Tone::Plate))),
            ("Only an icon", 32.0, &|c, id, at, state| icon_button(c, id, at, state, None)),
        ]),
        ("To set something", vec![
            ("Switch", widgets::SWITCH_H, &switch),
            ("Slider", 16.0, &|c, id, [x, y], state| {
                let track = [x, y + 5.0, WIDE, 6.0];
                match state {
                    State::Resting | State::Keys => widgets::slider(c, id, track, 0.6),
                    State::Off => widgets::slider_off(c, id, track, 0.6),
                    _ => return None,
                }
                Some(([x - 8.0, y - 3.0, WIDE + 16.0, 22.0], 10.0))
            }),
            ("Small slider", 16.0, &|c, id, [x, y], state| {
                state.hover().filter(|hover| !hover)?;
                widgets::small_slider(c, id, [x, y + 6.0, WIDE, 4.0], 0.6);
                Some(([x - 6.0, y - 3.0, WIDE + 12.0, 22.0], 10.0))
            }),
            ("Field", 38.0, &|c, id, at, state| field(c, id, at, state, TextInput::default(), "kettle")),
            ("Field for a password", 38.0, &|c, id, at, state| field(c, id, at, state, TextInput::password(), "kettle")),
            ("Field, and it was wrong", 38.0, &|c, id, at, state| {
                let mut wrong = TextInput::password();
                wrong.error = true;
                field(c, id, at, state, wrong, "")
            }),
            ("Field for a shortcut", 36.0, &|c, id, [x, y], state| {
                let keys = match state {
                    State::Chosen => Keys::Waits,
                    State::Off | State::Pressed => return None,
                    _ => Keys::Has(&["Super", "C"]),
                };
                let rect = [x, y, WIDE, 36.0];
                widgets::key_field(c, id, rect, keys, state == State::Pointer);
                Some((rect, corner::BUTTON))
            }),
            ("One of several", 36.0, &|c, id, [x, y], state| {
                state.hover().filter(|_| state != State::Pointer)?;
                let track = [x, y, WIDE, 36.0];
                let segments = widgets::segment_rects(track, 2, 3.0, 3.0, 30.0, None);
                widgets::segmented(c, id, track, 12.0, Tone::Plate, &segments, 9.0, 0, Tone::Chosen);
                for (i, (rect, name)) in segments.iter().zip(["Picture", "Video"]).enumerate() {
                    let ink = if i == 0 { Tone::Text } else { Tone::Quiet };
                    widgets::centred_text(c, &format!("{id}.{name}"), name, *rect, text::ROW, 500, ink.rgba());
                }
                Some((segments[1], 9.0))
            }),
            ("Drop-down", 28.0, &|c, id, [x, y], state| {
                let hover = state.hover()?;
                let right = x + c.measure("3 seconds", text::SMALL, 400, 0.0) + 35.0;
                let rect = widgets::dropdown(c, id, right, y, 28.0, 8.0, Tone::Key, "3 seconds", text::SMALL, (10.0, 6.0, 8.0), ("chevron-down", 11.0), hover);
                Some((rect, 8.0))
            }),
        ]),
        ("To choose from", vec![
            ("Card", 64.0, &|c, id, [x, y], state| {
                let chosen = state == State::Chosen;
                let hover = state.hover().or(chosen.then_some(false))?;
                let rect = [x, y, WIDE, 64.0];
                widgets::choice(c, id, rect, widgets::fill(Tone::Plate, hover), chosen);
                widgets::centred_text(c, &format!("{id}.name"), "Window", rect, text::NORMAL, 500, Tone::Text.rgba());
                Some((rect, corner::PLATE))
            }),
            ("Tile", 58.0, &|c, id, [x, y], state| {
                let rect = [x, y, WIDE, 58.0];
                widgets::tile(c, id, rect, state.hover()?);
                TwoLines::new("Battery", "72% \u{00B7} 4h 10m").draw(c, [&format!("{id}.title"), &format!("{id}.detail")], [x + 14.0, y + 12.5]);
                Some((rect, corner::PLATE))
            }),
            ("Pill", 30.0, &|c, id, [x, y], state| {
                let chosen = state == State::Chosen;
                let hover = state.hover().or(chosen.then_some(false))?;
                let rect = [x, y, widgets::chip_width(c, "Morning"), 30.0];
                widgets::pill(c, id, rect, "Morning", chosen, hover);
                Some((rect, 15.0))
            }),
            ("Pill, only its outline", 30.0, &|c, id, [x, y], state| {
                let hover = state.hover()?;
                let rect = [x, y, widgets::chip_width(c, "Save this view"), 30.0];
                widgets::outline_pill(c, id, rect, "Save this view", hover);
                Some((rect, 15.0))
            }),
            ("Row", height::ROW, &|c, id, [x, y], state| {
                let hover = state.hover()?;
                let rect = [x, y, WIDE, height::ROW];
                widgets::row(c, id, rect, hover);
                in_row(c, id, rect, "Kitchen");
                Some((rect, corner::ROW))
            }),
            ("Row in a group", height::ROW, &|c, id, [x, y], state| {
                let edge = match state {
                    State::Resting | State::Keys => Edge::Plain,
                    State::Chosen => Edge::Chosen,
                    _ => return None,
                };
                let rect = [x, y, WIDE, height::ROW];
                c.plate(&format!("{id}.bed"), rect, corner::PLATE, Tone::Bed);
                widgets::row_edge(c, rect, edge);
                in_row(c, id, rect, "Speakers");
                if edge == Edge::Chosen {
                    c.icon(&format!("{id}.check"), "check", x + WIDE - 26.0, y + 15.0);
                }
                Some((rect, corner::ROW))
            }),
            ("Page in a window's list", 36.0, &|c, id, [x, y], state| {
                let here = state == State::Chosen;
                let hover = state.hover().or(here.then_some(false))?;
                let rect = [x, y, WIDE, 36.0];
                widgets::side_row(c, id, rect, ("settings", "World"), here, hover);
                Some((rect, corner::BUTTON))
            }),
            ("Colour", 26.0, &|c, id, [x, y], state| {
                let chosen = state == State::Chosen;
                state.hover().filter(|_| state != State::Pointer).or(chosen.then_some(false))?;
                let rect = [x + 4.0, y, 26.0, 26.0];
                widgets::swatch(c, id, rect, Tone::Accent.rgba(), chosen, Tone::Card.rgba());
                Some((rect, 13.0))
            }),
        ]),
    ]
}

fn button(c: &mut Canvas, id: &str, [x, y]: [f32; 2], state: State, height: f32, button: Button) -> Ring {
    let waits = button.is(Style::Waits);
    let hover = state.hover().or(waits.then_some(false))?;
    let rect = [x, y, button.width(c), height];
    button.draw(c, id, rect, hover);
    Some(button.ring(rect))
}

fn icon_button(c: &mut Canvas, id: &str, [x, y]: [f32; 2], state: State, base: Option<Tone>) -> Ring {
    let hover = state.hover()?;
    let rect = [x, y, 32.0, 32.0];
    Button::icon(base).draw(c, id, rect, hover);
    let (w, h) = crate::icons::size("settings").unwrap_or_default();
    c.icon(&format!("{id}.icon"), "settings", x + (32.0 - w) * 0.5, y + (32.0 - h) * 0.5);
    Some((rect, corner::BUTTON))
}

fn switch(c: &mut Canvas, id: &str, [x, y]: [f32; 2], state: State) -> Ring {
    let rect = [x, y, widgets::SWITCH_W, widgets::SWITCH_H];
    match state {
        State::Resting | State::Keys | State::Pressed => widgets::switch(c, id, rect, 0.0),
        State::Chosen => widgets::switch(c, id, rect, 1.0),
        State::Off => widgets::switch_disabled(c, id, rect),
        _ => return None,
    }
    Some((rect, 10.0))
}

fn field(c: &mut Canvas, id: &str, [x, y]: [f32; 2], state: State, mut input: TextInput, text: &str) -> Ring {
    if matches!(state, State::Pointer | State::Pressed | State::Off) {
        return None;
    }
    let wrong = input.error;
    input.insert(text);
    input.error = wrong;
    let rect = [x, y, WIDE, 38.0];
    widgets::text_input(c, id, rect, &input, state != State::Resting, state == State::Keys);
    Some((rect, 10.0))
}

fn in_row(c: &mut Canvas, id: &str, rect: Rect, name: &str) {
    let (h, _) = crate::text::css_box(&c.font, text::NORMAL, 400);
    c.text(&format!("{id}.name"), name, rect[0] + pad::INSIDE, rect[1] + (rect[3] - h) * 0.5, text::NORMAL, 400, 0.0, Tone::Text.rgba());
}

/// What only has one look, beside each other.
fn without_states(c: &mut Canvas, y: f32) -> f32 {
    let top = section(c, "With one look", y);
    let at = |i: usize| LEFT + 424.0 * i as f32;
    let note = |c: &mut Canvas, name: &str, x: f32, y: f32| {
        c.text(&format!("sheet.name.{name}"), name, x, y, text::ROW, 400, 0.0, Tone::Soft.rgba());
    };

    // Its plates stand 16 from the side of a card.
    let x = at(0);
    note(c, "Group of rows", x, top);
    widgets::group(c, "sheet.group", x - pad::CARD, top + 24.0, 2.0 * height::ROW);
    for (i, name) in ["Kitchen", "Hall"].into_iter().enumerate() {
        in_row(c, &format!("sheet.group.{i}"), [x, top + 24.0 + height::ROW * i as f32, width::PLATE, height::ROW], name);
    }
    note(c, "Group whose rows have the edges", x, top + 128.0);
    widgets::bed(c, "sheet.bed", x - pad::CARD, top + 152.0, 2.0 * height::ROW);
    for (i, name) in ["Kitchen", "Hall"].into_iter().enumerate() {
        let rect = [x, top + 152.0 + height::ROW * i as f32, width::PLATE, height::ROW];
        widgets::row_edge(c, rect, Edge::Plain);
        in_row(c, &format!("sheet.bed.{i}"), rect, name);
    }
    note(c, "In place of an empty list", x, top + 256.0);
    widgets::empty_line(c, "sheet.empty", x, top + 272.0, "No networks found");

    let x = at(1);
    note(c, "Small heading, with its line and a remark", x, top);
    widgets::section_label(c, "sheet.heading", x, top + 28.0, x + width::PLATE, "Other networks", true, Some("Looking\u{2026}"));
    note(c, "Chip with an icon; its ring; the large ring", x, top + 64.0);
    widgets::chip(c, "sheet.chip", [x, top + 94.0, 38.0, 38.0], Tone::Key);
    c.icon("sheet.chip.icon", "focus", x + 11.0, top + 105.0);
    let ring = [x + 64.0, top + 94.0, 38.0, 38.0];
    widgets::ring(c, "sheet.ring", ring, 0.7, Tone::Text.rgba());
    widgets::chip(c, "sheet.ring.chip", ring, Tone::Key);
    widgets::big_ring(c, "sheet.big-ring", [x + 128.0, top + 88.0, 76.0, 76.0], 0.7, Tone::Card);
    note(c, "A step of a plan: done, now, still to come", x, top + 184.0);
    for (i, step) in [Step::Done, Step::Current, Step::Pending].into_iter().enumerate() {
        widgets::step_mark(c, &format!("sheet.step.{i}"), [x + 36.0 * i as f32, top + 210.0, 20.0, 20.0], step);
    }
    note(c, "Square in a colour", x, top + 256.0);
    widgets::colour_well(c, "sheet.well", [x, top + 282.0, 22.0, 22.0], 6.0, Tone::Accent.design());

    let x = at(2);
    note(c, "Menu: a row under the pointer, and with the keys on it", x, top);
    menu(c, "sheet.menu.pointer", [x, top + 24.0], false);
    menu(c, "sheet.menu.keys", [x + 208.0, top + 24.0], true);
    note(c, "Hint; the row of names", x, top + 184.0);
    hint(c, [x, top + 210.0], &["Nothing else is open"], None);
    hint(c, [x + 208.0, top + 210.0], &["Firefox", "Code"], Some(1));
    note(c, "A shortcut something else has", x, top + 256.0);
    widgets::key_field(c, "sheet.shortcut", [x, top + 280.0, WIDE, 36.0], Keys::Taken(&["Super", "C"]), false);

    parts(c, top + 352.0)
}

/// What panels and cards are put together from.
fn parts(c: &mut Canvas, top: f32) -> f32 {
    let at = |i: usize| LEFT + 424.0 * i as f32;
    let note = |c: &mut Canvas, name: &str, x: f32, y: f32| {
        c.text(&format!("sheet.name.{name}"), name, x, y, text::ROW, 400, 0.0, Tone::Soft.rgba());
    };

    let x = at(0);
    note(c, "Group with a line between its rows", x, top);
    widgets::group(c, "sheet.lined", x - pad::CARD, top + 24.0, 3.0 * 45.0);
    widgets::lines_between(c, "sheet.lined", [x, top + 24.0, width::PLATE], &[45.0; 3], widgets::faint(0.05, Tone::Plate));
    for (i, name) in ["Delay", "Show the cursor", "Also copy it"].into_iter().enumerate() {
        in_row(c, &format!("sheet.lined.{i}"), [x, top + 24.0 + 45.0 * i as f32, width::PLATE, 44.0], name);
    }
    note(c, "Where a list goes on", x, top + 180.0);
    widgets::goes_on(c, "sheet.goes-on", [x, top + 204.0, width::PLATE], 1.0);

    let x = at(1);
    note(c, "Chips: an app's, a device's, and one that is connected", x, top);
    widgets::app_chip(c, "sheet.app", [x, top + 25.0], None, "tray-chat");
    widgets::device_chip(c, "sheet.device", [x + 64.0, top + 24.0], "bt-headphones", false);
    widgets::device_chip(c, "sheet.connected", [x + 128.0, top + 24.0], "bt-headphones", true);
    note(c, "A name with a quieter line under it", x, top + 76.0);
    TwoLines::new("Headphones", "Connected").draw(c, ["sheet.two.title", "sheet.two.detail"], [x, top + 100.0]);
    note(c, "Signs with words: a warning, a remark, done", x, top + 152.0);
    for (i, (sign, words)) in [(Sign::Warns, "May have unsaved work"), (Sign::Tells, "Caps Lock is on."), (Sign::Done, "Closed")].into_iter().enumerate() {
        widgets::signed(c, &format!("sheet.sign.{i}"), [x, top + 172.0 + 24.0 * i as f32, 24.0], sign, 8.0, (words, text::CARD_QUIET));
    }

    let x = at(2);
    note(c, "Card that stands on its own, with keys on it", x, top);
    let card = [x + 8.0, top + 28.0, 300.0, 72.0];
    widgets::surface(c, "sheet.surface", card, corner::CARD);
    let cap = widgets::key_cap(c, "sheet.cap", [card[0] + 20.0, card[1] + 36.0], "Super");
    widgets::key_cap(c, "sheet.cap.2", [card[0] + 28.0 + cap, card[1] + 36.0], "C");
    note(c, "A window of Spatil's own, with its list", x, top + 128.0);
    let window = [x, top + 152.0, width::PLATE, 88.0];
    widgets::window_ground(c, "sheet.window", window);
    widgets::side(c, "sheet.side", [window[0], window[1], 148.0, window[3]]);
    widgets::side_row(c, "sheet.side.0", [x + 8.0, window[1] + 8.0, 132.0, 36.0], ("settings", "World"), true, false);
    widgets::side_row(c, "sheet.side.1", [x + 8.0, window[1] + 46.0, 132.0, 36.0], ("settings", "Keys"), false, false);
    top + 272.0
}

/// A label over everything, one after the other, and maybe one of them chosen.
fn hint(c: &mut Canvas, [x, y]: [f32; 2], words: &[&str], chosen: Option<usize>) {
    let (mut panels, mut runs) = (Vec::new(), Vec::new());
    let wide = words.iter().map(|words| c.measure(words, text::NORMAL, 400, 0.0) + 20.0).collect::<Vec<_>>();
    let mut over = Overlay { panels: &mut panels, runs: &mut runs, alpha: 1.0 };
    over.ground([x, y, wide.iter().sum::<f32>() + 8.0, 34.0], corner::WORDS);
    let mut at = x + 4.0;
    for (i, (words, wide)) in words.iter().zip(wide).enumerate() {
        if chosen == Some(i) {
            over.chosen([at, y + 4.0, wide, 26.0], corner::CAP, false);
        }
        over.words(words, [at + 10.0, y + 8.0], text::NORMAL, Tone::Text.rgba());
        at += wide;
    }
    c.ready_made(panels, runs);
}

fn menu(c: &mut Canvas, id: &str, at: [f32; 2], by_keys: bool) {
    let row = |label: &str| MenuNode { label: label.into(), ..Default::default() };
    let children = vec![
        MenuNode { toggle: Some(Toggle::Checkmark(true)), ..row("Connected") },
        row("Rename"),
        MenuNode { separator: true, ..Default::default() },
        MenuNode { enabled: false, ..row("Not now") },
        MenuNode { submenu: true, ..row("More") },
    ];
    let mut menu = MenuRuntime::default();
    menu.open_root(id.into(), String::new(), MenuNode { children, ..Default::default() }, [at[0], at[1], 1.0, 1.0]);
    menu.highlight(Some(1));
    if let Some(open) = menu.open.as_mut() {
        open.by_keys = by_keys;
    }
    // Long enough to have come all the way in.
    let font = c.font.clone();
    for _ in 0..120 {
        let _ = menu.tick_in(16.0, &font, 13.0, [at[0], at[1], 300.0, 300.0]);
    }
    let (mut panels, mut runs) = (Vec::new(), Vec::new());
    menu.draw(&font, 13.0, &mut panels, &mut runs);
    c.ready_made(panels, runs);
}

#[cfg(test)]
#[path = "tests/sheet.rs"]
mod tests;
