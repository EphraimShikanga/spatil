//! What panels are put together from: lines, chips, signs, two lines of text, and the Settings window's ground.

use super::{Rect, card, over, with_canvas_alpha};
use crate::canvas::Canvas;
use crate::render::panel::PanelInstance;
use crate::size::{LINE, corner, text};
use crate::tone::{Edge, Paint, Tone};

/// White, this faint, over what the line lies on.
pub fn faint(strength: f32, on: Tone) -> [f32; 4] {
    over(Tone::White, strength, on)
}

/// A line between two parts, from (`x`, `top`) and `wide`.
pub fn divider(c: &mut Canvas, id: &str, [x, top, wide]: [f32; 3], ink: impl Into<Paint>) {
    c.plate(id, [x, top, wide, LINE], 0.0, ink);
}

/// Where the line under each row is, but for the last. A row's height counts its line.
pub(super) fn line_tops(top: f32, heights: &[f32]) -> impl Iterator<Item = f32> {
    let but_last = &heights[..heights.len().saturating_sub(1)];
    but_last.iter().scan(top, |y, height| {
        *y += height;
        Some(*y - LINE)
    })
}

/// The lines between rows that are this tall.
pub fn lines_between(c: &mut Canvas, id: &str, [x, top, wide]: [f32; 3], heights: &[f32], ink: [f32; 4]) {
    for (i, y) in line_tops(top, heights).enumerate() {
        divider(c, &format!("{id}.divider.{i}"), [x, y, wide], ink);
    }
}

/// Where a list goes on beyond what is in sight. `shown`: how much of the line, from 0 to 1.
pub fn goes_on(c: &mut Canvas, id: &str, at: [f32; 3], shown: f32) {
    divider(c, id, at, super::with_alpha(Tone::Cut.rgba(), shown));
}

/// One line of text in the middle of a box `height` tall.
pub fn line(c: &mut Canvas, id: &str, words: &str, [x, top, height]: [f32; 3], (size, weight): (f32, u16), ink: [f32; 4]) {
    let (h, _) = crate::text::css_box(&c.font, size, weight);
    c.text(id, words, x, top + ((height - h) * 0.5).round(), size, weight, 0.0, ink);
}

/// A name, and a quieter line under it.
#[derive(Debug, Clone, Copy)]
pub struct TwoLines<'a> {
    pub title: &'a str,
    pub weight: u16,
    pub detail: &'a str,
    /// How wide they may be.
    pub room: f32,
    pub inks: [Tone; 2],
}

impl<'a> TwoLines<'a> {
    pub const fn new(title: &'a str, detail: &'a str) -> Self {
        Self { title, weight: 500, detail, room: f32::INFINITY, inks: [Tone::Text, Tone::Quiet] }
    }

    pub const fn weight(self, weight: u16) -> Self {
        Self { weight, ..self }
    }

    pub const fn room(self, room: f32) -> Self {
        Self { room, ..self }
    }

    pub const fn off(self) -> Self {
        Self { inks: [super::TEXT_3; 2], ..self }
    }

    pub fn draw(&self, c: &mut Canvas, [title, detail]: [&str; 2], [x, top]: [f32; 2]) {
        for (id, words, y, size, weight, ink) in [
            (title, self.title, top, text::NORMAL, self.weight, self.inks[0]),
            (detail, self.detail, top + 18.0, text::DETAIL, 400, self.inks[1]),
        ] {
            if self.room.is_finite() {
                let (words, _) = crate::text::fit(words, &c.font, size, weight, self.room);
                c.text(id, &words, x, y, size, weight, 0.0, ink.rgba());
            } else {
                c.text(id, words, x, y, size, weight, 0.0, ink.rgba());
            }
        }
    }
}

// ---- What can be chosen ----

/// Its plate lies under everything on it.
pub fn tile(c: &mut Canvas, id: &str, rect: Rect, hover: bool) {
    c.plate(id, rect, corner::PLATE, super::fill(Tone::Plate, hover));
}

/// The one that is chosen, in a list or a track.
pub fn chosen(c: &mut Canvas, id: &str, rect: Rect, radius: f32, tone: Tone) {
    c.plate(id, rect, radius, tone);
    c.edge(rect, radius, Edge::Chosen);
}

/// A card to choose, with a ring when it is.
pub fn choice(c: &mut Canvas, id: &str, rect: Rect, tone: Tone, chosen: bool) {
    card(c, id, rect, corner::PLATE, tone, chosen.then(|| (2.0, Tone::Text.rgba())));
    if chosen {
        c.edge(rect, corner::PLATE, Edge::Chosen);
    }
}

// ---- Chips with an icon ----

const SQUARE: f32 = 30.0;

pub fn square_chip(c: &mut Canvas, id: &str, [x, y]: [f32; 2]) {
    c.plate(&format!("{id}.chip"), [x, y, SQUARE, SQUARE], corner::BUTTON, Tone::Key);
}

/// A square chip with an app's own picture, or an icon while there is none.
pub fn app_chip(c: &mut Canvas, id: &str, [x, y]: [f32; 2], picture: Option<&str>, icon: &str) {
    square_chip(c, id, [x, y]);
    let id = format!("{id}.icon");
    match picture {
        Some(key) => c.pixmap(&id, key, [x + 7.0, y + 7.0, 16.0, 16.0]),
        None => c.icon(&id, icon, x + 7.0, y + 7.0),
    }
}

/// A round chip with a device's icon, in the accent while it is connected.
pub fn device_chip(c: &mut Canvas, id: &str, [x, y]: [f32; 2], icon: &str, on: bool) {
    c.plate(&format!("{id}.chip"), [x, y, 32.0, 32.0], 16.0, if on { Tone::Accent } else { Tone::Key });
    device_icon(c, &format!("{id}.icon"), icon, [x + 7.5, y + 7.5], if on { Tone::OnAccent } else { Tone::Soft });
}

/// A device's icon in `ink`: its own colour differs from file to file.
pub fn device_icon(c: &mut Canvas, id: &str, icon: &str, [x, y]: [f32; 2], ink: Tone) {
    let own = if crate::icons::markup(icon).is_some_and(|m| m.contains(Tone::Text.design())) { Tone::Text } else { Tone::Soft };
    c.icon_with(id, icon, x, y, &[(own, ink)]);
}

// ---- Signs with words ----

/// What a sign says before you read its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Warns,
    Tells,
    Done,
}

impl Sign {
    fn markup(self) -> String {
        let (ink, shape) = match self {
            Self::Warns => (Tone::Amber, r#"<path d="M8 1.6 15 14H1Z" stroke-width="1.6" stroke-linejoin="round"/><path d="M8 6v4M8 11.6v.6" stroke-width="1.7" stroke-linecap="round"/>"#),
            Self::Tells => (Tone::QuietOver, r#"<circle cx="8" cy="8" r="6.6" stroke-width="1.5"/><path d="M8 7.4v4M8 4.6v.5" stroke-width="1.7" stroke-linecap="round"/>"#),
            Self::Done => (Tone::Text, r#"<path d="m3 8.5 3.4 3.4L13 4.8" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#),
        };
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="{ink}">{shape}</svg>"#)
    }
}

/// How large a sign in a line is.
pub const SIGN: f32 = 16.0;

pub fn sign(c: &mut Canvas, id: &str, rect: Rect, sign: Sign) {
    c.svg(id, sign.markup(), rect);
}

/// A sign and a line of words after it. Returns where the words begin.
pub fn signed(c: &mut Canvas, id: &str, [x, top, height]: [f32; 3], what: Sign, gap: f32, (words, size): (&str, f32)) -> f32 {
    sign(c, &format!("{id}.sign"), [x, top + (height - SIGN) * 0.5, SIGN, SIGN], what);
    let left = x + SIGN + gap;
    line(c, id, words, [left, top, height], (size, 400), Tone::Text.rgba());
    left
}

// ---- The Settings window ----

const WINDOW_RADIUS: f32 = 16.0;

/// A window of Spatil's own.
pub fn window_ground(c: &mut Canvas, id: &str, rect: Rect) {
    c.plate(id, rect, WINDOW_RADIUS, Tone::Window);
    let light = with_canvas_alpha(c, faint(0.06, Tone::Window));
    c.panel(&format!("{id}.highlight"), "outline", PanelInstance::inset(rect, WINDOW_RADIUS, 0.0, 1.0, 0.0, light), None);
}

/// The ground of the list at a window's left side.
pub fn side(c: &mut Canvas, id: &str, rect: Rect) {
    c.plate(id, rect, WINDOW_RADIUS, Tone::Side);
    // Only the window's own corners are round.
    let square = [rect[0] + rect[2] - WINDOW_RADIUS, rect[1], WINDOW_RADIUS, rect[3]];
    c.plate(&format!("{id}.square"), square, 0.0, Tone::Side);
    c.log_as(id, rect);
}

/// One page in that list.
pub fn side_row(c: &mut Canvas, id: &str, rect: Rect, (icon, label): (&str, &str), here: bool, hover: bool) {
    if here {
        c.plate(id, rect, corner::BUTTON, Tone::Here);
    } else {
        if hover {
            c.plate(&format!("{id}.hover"), rect, corner::BUTTON, Tone::Group);
        }
        c.hit(id, rect);
    }
    let ink = if here { Tone::Text } else { Tone::Soft };
    c.icon_with(&format!("{id}.icon"), icon, rect[0] + 10.0, rect[1] + 9.5, &[(Tone::Bare, ink)]);
    c.text(id, label, rect[0] + 37.0, rect[1] + 9.0, text::NORMAL, 400, 0.0, ink.rgba());
}
