//! The line on an app that doesn't answer, drawn once for what it says, and where it goes on a window.

use spatil_hud::icons;
use spatil_hud::text;
use spatil_hud::tone::{self, Edge, Tone};
use spatil_hud::widgets::held_in_markup;
use spatil_hud::size::{self, corner, gap, height, pad};
use spatil_services::tray::TrayPixmap;

use crate::state::window_back::words_over;

const INK: Tone = Tone::Text;
const QUIET: Tone = Tone::QuietOver;
const SURFACE: Tone = Tone::Card;
const KEY: Tone = Tone::Key;
/// A button under the pointer.
const LIT: Tone = Tone::KeyLit;
const ACCENT: Tone = Tone::AccentLine;
const AMBER: Tone = Tone::Amber;

const TITLE: f32 = size::text::TITLE;
const LABEL: f32 = size::text::CARD;
const SMALL: f32 = size::text::NORMAL;
const SMALL_LINE: f32 = 18.0;
const WIDEST_SMALL: f32 = 420.0;
const WIDEST_TITLE: f32 = 360.0;
const BUTTON: f32 = height::BANNER_BUTTON;
const PAD: [f32; 3] = [20.0, 14.0, 16.0];
const GAP: f32 = 12.0;
/// Round the button the keys are on.
const RING: f32 = 5.0;
/// Room for the shadow around it.
pub(crate) const AROUND: f32 = 26.0;
/// From the window's bottom edge.
const LOW: f32 = 32.0;
/// The most of a window's width and height it takes.
const ROOM: [f32; 2] = [0.94, 0.5];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Wait,
    Close,
}

/// All that its picture depends on.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Look {
    pub app: String,
    /// What goes with it, and which keys work.
    pub small: Vec<String>,
    /// What the keys are on, and what the pointer is.
    pub ring: Option<Choice>,
    pub lit: Option<Choice>,
    /// What the button is down on.
    pub held: Option<Choice>,
    pub font: String,
    pub tones: tone::Look,
    /// Pixels of the picture to one of its own.
    pub scale: f32,
}

pub(crate) struct Plate {
    pub picture: TrayPixmap,
    /// Without the room around it.
    pub size: [f32; 2],
    /// Wait, and Close it.
    pub buttons: [[f32; 4]; 2],
}

/// Where it goes on a window of that size: its left top corner, and how much larger than itself it is.
pub(crate) fn place(window: [f32; 2], size: [f32; 2], larger: f32) -> ([f32; 2], f32) {
    let k = larger.min(window[0] * ROOM[0] / size[0]).min(window[1] * ROOM[1] / size[1]);
    let low = (LOW * larger.max(1.0)).min(window[1] * 0.1);
    ([(window[0] - size[0] * k) / 2.0, window[1] - size[1] * k - low], k)
}

/// The names of the other windows that go with an app.
pub(crate) fn also_closes(others: &[String]) -> Option<String> {
    let quoted = |name: &String| format!("\u{201C}{name}\u{201D}");
    let named = match others {
        [] => return None,
        [one] => quoted(one),
        [one, two] => format!("{} and {}", quoted(one), quoted(two)),
        [one, two, rest @ ..] => format!("{}, {} and {} more", quoted(one), quoted(two), rest.len()),
    };
    Some(format!("Closing it also closes {named}."))
}

pub(crate) fn draw(look: &Look) -> Option<Plate> {
    text::ensure_fonts();
    look.tones.wear();
    let font = look.font.as_str();
    let (title, title_w) = text::fit(&format!("{} isn\u{2019}t responding", look.app), font, TITLE, 500, WIDEST_TITLE);
    let widths = ["Wait", "Close it"].map(|label| text::measure(label, font, LABEL, 500) + 2.0 * pad::CARD_BUTTON);
    let first = PAD[0] + 16.0 + 10.0 + title_w + 24.0;
    let wide = first + widths[0] + gap::CARD_BUTTONS + widths[1] + PAD[2];
    let small: Vec<Vec<String>> = look.small.iter().map(|words| text::wrap(words, font, SMALL, 400, WIDEST_SMALL.min(wide - 2.0 * PAD[0]), 3)).collect();
    let more: f32 = small.iter().map(|lines| GAP + lines.len() as f32 * SMALL_LINE).sum();
    let size = [wide.ceil(), (2.0 * PAD[1] + BUTTON + more).ceil()];
    let buttons = [[first, PAD[1], widths[0], BUTTON], [first + widths[0] + gap::CARD_BUTTONS, PAD[1], widths[1], BUTTON]];

    let mut shapes = String::new();
    // A blur, as rings that add up.
    for i in 0..13 {
        let out = i as f32 * 2.0 - 4.0;
        shapes += &rounded([-out, 6.0 - out, size[0] + 2.0 * out, size[1] + 2.0 * out], corner::NOTE + out, Tone::Black, 0.045);
    }
    shapes += &rounded([0.0, 0.0, size[0], size[1]], corner::NOTE, SURFACE, 1.0);
    shapes += &match look.tones.more {
        true => edge([0.0, 0.0, size[0], size[1]], corner::NOTE),
        false => outline([0.5, 0.5, size[0] - 1.0, size[1] - 1.0], corner::NOTE - 0.5, 1.0, Tone::White, 0.1),
    };
    for (rect, choice) in buttons.into_iter().zip([Choice::Wait, Choice::Close]) {
        shapes += &rounded(rect, corner::CARD_BUTTON, if look.lit == Some(choice) { LIT } else { KEY }, 1.0);
        if look.held == Some(choice) && look.lit == look.held {
            shapes += &rounded(rect, corner::CARD_BUTTON, Tone::Black, held_in_markup());
        }
        if look.tones.more {
            shapes += &edge(rect, corner::CARD_BUTTON);
        }
        if look.ring == Some(choice) {
            let [x, y, w, h] = rect;
            shapes += &outline([x - RING, y - RING, w + 2.0 * RING, h + 2.0 * RING], corner::CARD_BUTTON + RING, 2.0, ACCENT, 1.0);
        }
    }
    let [sign_x, sign_y] = [PAD[0], PAD[1] + BUTTON / 2.0 - 8.0];
    shapes += &format!(
        r#"<g transform="translate({sign_x} {sign_y})" fill="none" stroke="{AMBER}"><path d="M8 1.6 15 14H1Z" stroke-width="1.6" stroke-linejoin="round"/><path d="M8 6v4M8 11.6v.6" stroke-width="1.7" stroke-linecap="round"/></g>"#
    );
    let [w, h] = size.map(|side| side + 2.0 * AROUND);
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><g transform="translate({AROUND} {AROUND})">{shapes}</g></svg>"#);
    let drawn = icons::rasterize(&svg, look.scale)?;
    let mut picture = TrayPixmap { width: drawn.width, height: drawn.height, bgra: drawn.bgra };

    let mut write = |words: &str, at: [f32; 2], line: f32, size: f32, weight: u16, ink: Tone| {
        let k = look.scale;
        let (height, ascent) = text::css_box(font, size * k, weight);
        let baseline = (AROUND + at[1]) * k + (line * k - height) / 2.0 + ascent;
        words_over(&mut picture, &text::shape(words, font, size * k, weight), ((AROUND + at[0]) * k).round() as i32, baseline.round() as i32, ink);
    };
    write(&title, [PAD[0] + 26.0, PAD[1]], BUTTON, TITLE, 500, INK);
    for (rect, label) in buttons.iter().zip(["Wait", "Close it"]) {
        write(label, [rect[0] + pad::CARD_BUTTON, rect[1]], BUTTON, LABEL, 500, INK);
    }
    let mut y = PAD[1] + BUTTON;
    for lines in &small {
        y += GAP;
        for line in lines {
            write(line, [PAD[0], y], SMALL_LINE, SMALL, 400, QUIET);
            y += SMALL_LINE;
        }
    }
    Some(Plate { picture, size, buttons })
}

fn rounded([x, y, w, h]: [f32; 4], radius: f32, fill: Tone, alpha: f32) -> String {
    format!(r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{radius}" fill="{fill}" fill-opacity="{alpha}"/>"#)
}

/// Inside `rect`, as edges are drawn everywhere.
fn edge([x, y, w, h]: [f32; 4], radius: f32) -> String {
    let thick = Edge::Plain.width();
    let half = thick / 2.0;
    outline([x + half, y + half, w - thick, h - thick], radius - half, thick, Edge::Plain.tone(), 1.0)
}

fn outline([x, y, w, h]: [f32; 4], radius: f32, thick: f32, ink: Tone, alpha: f32) -> String {
    format!(
        r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{radius}" fill="none" stroke="{ink}" stroke-opacity="{alpha}" stroke-width="{thick}"/>"#
    )
}

#[cfg(test)]
#[path = "../tests/state/frozen_plate.rs"]
mod tests;
