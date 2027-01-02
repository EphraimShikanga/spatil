//! Where you type: how it looks, and for text that may be known here, what it holds.

use super::{Rect, with_canvas_alpha};
use crate::canvas::Canvas;
use crate::render::panel::PanelInstance;
use crate::size::{corner, pad, text};
use crate::tone::{Edge, Look, Tone, paint};

/// How a field looks. What is in it, its own painter knows.
#[derive(Debug, Clone, Copy)]
pub struct Field {
    pub radius: f32,
    pub ground: Tone,
    /// Round it: how thick, and its colour.
    pub line: Option<(f32, [f32; 4])>,
}

impl Field {
    pub const fn new(radius: f32) -> Self {
        Self { radius, ground: Tone::Well, line: None }
    }

    pub const fn on(self, ground: Tone) -> Self {
        Self { ground, ..self }
    }

    pub const fn line(self, thick: f32, color: [f32; 4]) -> Self {
        Self { line: Some((thick, color)), ..self }
    }

    pub fn draw(self, c: &mut Canvas, id: &str, rect: Rect) {
        c.plate(id, rect, self.radius, self.ground);
        if self.ground.edge().is_none() {
            c.edge(rect, self.radius, Edge::Plain);
        }
        if let Some((thick, color)) = self.line {
            c.panel(&format!("{id}.ring"), "outline", PanelInstance::outline(rect, self.radius, thick, color), Some(color));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKey {
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    Enter,
    Escape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputOutcome {
    Edited,
    Submit,
    Cancel,
    Ignored,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextInput {
    pub text: String,
    cursor: usize,
    pub password: bool,
    /// The last attempt failed: the ring is amber until the next edit.
    pub error: bool,
}

impl TextInput {
    pub fn password() -> Self {
        Self { password: true, ..Self::default() }
    }

    fn byte(&self, chars: usize) -> usize {
        self.text.char_indices().nth(chars).map_or(self.text.len(), |(i, _)| i)
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn insert(&mut self, s: &str) {
        let s: String = s.chars().filter(|c| !c.is_control()).collect();
        if s.is_empty() {
            return;
        }
        let at = self.byte(self.cursor);
        self.text.insert_str(at, &s);
        self.cursor += s.chars().count();
        self.error = false;
    }

    pub fn key(&mut self, key: InputKey) -> InputOutcome {
        match key {
            InputKey::Backspace if self.cursor > 0 => {
                let (a, b) = (self.byte(self.cursor - 1), self.byte(self.cursor));
                self.text.replace_range(a..b, "");
                self.cursor -= 1;
                self.error = false;
            }
            InputKey::Delete if self.cursor < self.len() => {
                let (a, b) = (self.byte(self.cursor), self.byte(self.cursor + 1));
                self.text.replace_range(a..b, "");
                self.error = false;
            }
            InputKey::Left => self.cursor = self.cursor.saturating_sub(1),
            InputKey::Right => self.cursor = (self.cursor + 1).min(self.len()),
            InputKey::Home => self.cursor = 0,
            InputKey::End => self.cursor = self.len(),
            InputKey::Enter => return InputOutcome::Submit,
            InputKey::Escape => return InputOutcome::Cancel,
            _ => return InputOutcome::Ignored,
        }
        InputOutcome::Edited
    }

    /// What is drawn: bullets for a password, with the 2px tracking the design gives them.
    pub fn shown(&self) -> (String, f32) {
        if self.password { ("\u{2022}".repeat(self.len()), 2.0) } else { (self.text.clone(), 0.0) }
    }
}

/// How round a one-line field in a panel is.
const ROUND: f32 = 10.0;

/// A field with its text in it; the caret does not blink.
/// `ringed`: the keys' ring is round it, in place of its own.
pub fn text_input(c: &mut Canvas, id: &str, rect: Rect, input: &TextInput, focused: bool, ringed: bool) {
    let mut field = Field::new(ROUND);
    if (focused || input.error) && !(ringed && !input.error) {
        let ink = paint(if input.error { Tone::Amber } else { Tone::AccentLine });
        field = field.line(if Look::worn().more { 2.5 } else { 1.0 }, with_canvas_alpha(c, ink));
    }
    field.draw(c, id, rect);
    if ringed && !input.error {
        c.edge(rect, ROUND, Edge::Plain);
    }
    let (shown, tracking) = input.shown();
    let (h, _) = crate::text::css_box(&c.font, text::NORMAL, 400);
    let (x, top) = (rect[0] + pad::INSIDE, rect[1] + (rect[3] - h) * 0.5);
    c.text(&format!("{id}.text"), &shown, x, top, text::NORMAL, 400, tracking, Tone::Text.rgba());
    if focused {
        let before: String = shown.chars().take(input.cursor()).collect();
        let cx = x + c.measure(&before, text::NORMAL, 400, tracking);
        c.caret(&format!("{id}.caret"), [cx, top, 1.0, h]);
    }
}

/// A field that waits for keys to be pressed, or says which ones it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keys<'a> {
    Has(&'a [&'a str]),
    Waits,
    /// Something else has them already.
    Taken(&'a [&'a str]),
}

pub fn key_field(c: &mut Canvas, id: &str, rect: Rect, keys: Keys, hover: bool) {
    let field = Field::new(corner::BUTTON);
    let field = match keys {
        Keys::Has(_) if hover => field.on(Tone::PlateHover),
        Keys::Has(_) => field,
        Keys::Waits => field.line(1.5, with_canvas_alpha(c, Tone::AccentLine.rgba())),
        Keys::Taken(_) => field.line(1.5, with_canvas_alpha(c, Tone::Amber.rgba())),
    };
    field.draw(c, id, rect);
    let middle = rect[1] + rect[3] * 0.5;
    match keys {
        Keys::Waits => super::line(c, id, "Press the keys", [rect[0] + pad::INSIDE, rect[1], rect[3]], (text::ROW, 400), Tone::Quiet.rgba()),
        Keys::Has(keys) | Keys::Taken(keys) => {
            let mut x = rect[0] + 6.0;
            for (i, key) in keys.iter().enumerate() {
                x += super::key_cap(c, &format!("{id}.{i}"), [x, middle], key) + 5.0;
            }
        }
    }
}
