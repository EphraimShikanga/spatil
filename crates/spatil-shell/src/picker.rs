//! "An app wants to see your screen": every window and screen it may be shown, and your answer.

use spatil_hud::canvas::{Align, Canvas};
use spatil_hud::tone::Tone;
use spatil_hud::widgets::{Button, Style, choice, held, inside, surface, with_alpha};
use spatil_hud::size::{corner, gap, height, pad, text};

/// Something an app may be shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub name: String,
    /// The app's name, or a screen's size.
    pub about: String,
    /// Its picture's key and size.
    pub picture: Option<(String, (u32, u32))>,
    pub screen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Offer(usize),
    Share,
    No,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

/// What is being asked, and what you have chosen so far.
#[derive(Debug, Clone, Default)]
pub struct Picker {
    /// Windows first, then screens.
    pub offers: Vec<Offer>,
    /// None until you choose, so that a key meant for an app shares nothing.
    pub chosen: Option<usize>,
    /// It was shown this before, and asks for the same.
    pub again: bool,
    /// Messages wait while a screen is shared.
    pub holds_messages: bool,
    /// The first line of tiles in sight, while they don't all fit.
    first: usize,
}

const WIDE: f32 = 720.0;
const MARGIN: f32 = pad::ASKS;
const ACROSS: usize = 3;
const BETWEEN: f32 = 14.0;
const TILE_W: f32 = (WIDE - 2.0 * MARGIN - BETWEEN * 2.0) / 3.0;
const THUMB_H: f32 = 118.0;
const TILE_H: f32 = THUMB_H + 58.0;
const LINE_H: f32 = TILE_H + BETWEEN;
const HEADING_H: f32 = 30.0;
const HEAD: f32 = 92.0;
const FOOT: f32 = 76.0;
/// Between the card and the edge of the screen, at least.
const ROOM: f32 = 24.0;

/// The room a picture has in its tile, in logical pixels.
pub const PICTURE: [f32; 2] = [TILE_W - 20.0, THUMB_H - 10.0];

#[derive(Debug, Clone, PartialEq)]
struct Line {
    screens: bool,
    /// It has the heading of its kind over it.
    heads: bool,
    offers: std::ops::Range<usize>,
}

/// Where everything is on a screen of this size.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub card: [f32; 4],
    /// Each heading in sight and its top.
    headings: Vec<(&'static str, f32)>,
    pub tiles: Vec<(usize, [f32; 4])>,
    pub share: [f32; 4],
    pub no: [f32; 4],
}

fn lines(offers: &[Offer], across: usize) -> Vec<Line> {
    let windows = offers.iter().filter(|o| !o.screen).count();
    let mut out = Vec::new();
    for (screens, all) in [(false, 0..windows), (true, windows..offers.len())] {
        for start in all.clone().step_by(across) {
            out.push(Line { screens, heads: start == all.start, offers: start..(start + across).min(all.end) });
        }
    }
    out
}

fn tall(line: &Line) -> f32 {
    LINE_H + if line.heads { HEADING_H } else { 0.0 }
}

/// How many tiles fit beside each other.
fn across(screen: [f32; 4]) -> usize {
    let room = screen[2] - 2.0 * ROOM - 2.0 * MARGIN + BETWEEN;
    ((room / (TILE_W + BETWEEN)) as usize).clamp(1, ACROSS)
}

/// The last of `lines` that fits below `first`, plus one.
fn end(lines: &[Line], first: usize, room: f32) -> usize {
    let mut used = 0.0;
    let fits = lines[first..].iter().take_while(|line| {
        used += tall(line);
        used <= room
    });
    first + fits.count().max(1)
}

fn room(screen: [f32; 4]) -> f32 {
    screen[3] - 2.0 * ROOM - HEAD - FOOT
}

impl Picker {
    pub fn new(offers: Vec<Offer>, again: bool, holds_messages: bool) -> Self {
        Self { offers, again, holds_messages, ..Self::default() }
    }

    fn share_label(&self) -> &'static str {
        match self.chosen.and_then(|i| self.offers.get(i)) {
            Some(offer) if offer.screen => "Share this screen",
            _ => "Share this window",
        }
    }

    pub fn says(&self) -> &'static str {
        let screen = self.chosen.and_then(|i| self.offers.get(i)).is_some_and(|o| o.screen);
        match (self.again, screen && self.holds_messages) {
            (_, true) => "It sees only what you choose here, until you stop it. Messages wait until then.",
            (true, _) => "You shared this with it before. It sees nothing until you say yes.",
            (false, _) => "It sees only what you choose here, until you stop it.",
        }
    }

    pub fn title(&self) -> &'static str {
        match self.again {
            true => "An app wants to see your screen again",
            false => "An app wants to see your screen",
        }
    }

    pub fn layout(&self, screen: [f32; 4], font: &str) -> Layout {
        let across = across(screen);
        let all = lines(&self.offers, across);
        let first = self.first.min(all.len().saturating_sub(1));
        let shown = if all.is_empty() { 0..0 } else { first..end(&all, first, room(screen)) };
        let wide = 2.0 * MARGIN + TILE_W * across as f32 + BETWEEN * (across as f32 - 1.0);
        let high = HEAD + all[shown.clone()].iter().map(tall).sum::<f32>() + FOOT;
        let card = [
            (screen[0] + (screen[2] - wide) / 2.0).round(),
            (screen[1] + (screen[3] - high) / 2.0).round(),
            wide,
            high,
        ];
        let (mut headings, mut tiles, mut top) = (Vec::new(), Vec::new(), card[1] + HEAD);
        for line in &all[shown] {
            if line.heads {
                headings.push((if line.screens { "Screens" } else { "Windows" }, top));
                top += HEADING_H;
            }
            for (col, offer) in line.offers.clone().enumerate() {
                tiles.push((offer, [card[0] + MARGIN + col as f32 * (TILE_W + BETWEEN), top, TILE_W, TILE_H]));
            }
            top += LINE_H;
        }
        let foot = card[1] + high - 60.0;
        let label = |text: &str| Button::card(Style::Primary, text).weight(600).width_in(font);
        // As wide as the longer of its two labels, so that it doesn't jump.
        let share_w = label("Share this window").max(label("Share this screen"));
        let no_w = label("Don't share");
        let right = card[0] + wide - MARGIN;
        Layout {
            card,
            headings,
            tiles,
            share: [right - share_w, foot, share_w, height::CARD_BUTTON],
            no: [right - share_w - gap::CARD_BUTTONS - no_w, foot, no_w, height::CARD_BUTTON],
        }
    }

    /// Chooses with an arrow key; the first one takes the first offer.
    pub fn arrow(&mut self, way: Way, screen: [f32; 4]) {
        if self.offers.is_empty() {
            return;
        }
        let Some(at) = self.chosen else { return self.choose(0, screen) };
        let all = lines(&self.offers, across(screen));
        let Some(line) = all.iter().position(|line| line.offers.contains(&at)) else { return self.choose(0, screen) };
        let col = at - all[line].offers.start;
        let in_line = |line: usize| all[line].offers.start + col.min(all[line].offers.len() - 1);
        let to = match way {
            Way::Left => at.saturating_sub(1),
            Way::Right => (at + 1).min(self.offers.len() - 1),
            Way::Up => in_line(line.saturating_sub(1)),
            Way::Down => in_line((line + 1).min(all.len() - 1)),
        };
        self.choose(to, screen);
    }

    /// Tab: the next one, and from the last to the first again.
    pub fn step(&mut self, on: bool, screen: [f32; 4]) {
        let n = self.offers.len();
        if n == 0 {
            return;
        }
        let to = match (self.chosen, on) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(at), true) => (at + 1) % n,
            (Some(at), false) => (at + n - 1) % n,
        };
        self.choose(to, screen);
    }

    pub fn choose(&mut self, offer: usize, screen: [f32; 4]) {
        self.chosen = Some(offer);
        let all = lines(&self.offers, across(screen));
        let Some(line) = all.iter().position(|line| line.offers.contains(&offer)) else { return };
        self.first = self.first.min(line);
        while end(&all, self.first, room(screen)) <= line {
            self.first += 1;
        }
    }

    /// The wheel: other lines, while they don't all fit.
    pub fn scroll(&mut self, down: i32, screen: [f32; 4]) {
        let all = lines(&self.offers, across(screen));
        let last = (0..all.len()).find(|first| end(&all, *first, room(screen)) == all.len()).unwrap_or(0);
        self.first = (self.first as i32 + down).clamp(0, last as i32) as usize;
    }

    /// The offers changed: what was chosen stays chosen if it is still there.
    pub fn put_offers(&mut self, offers: Vec<Offer>, chosen: Option<usize>, screen: [f32; 4]) {
        self.offers = offers;
        self.chosen = None;
        self.scroll(0, screen);
        if let Some(chosen) = chosen {
            self.choose(chosen, screen);
        }
    }

    pub fn hit(&self, at: [f32; 2], screen: [f32; 4], font: &str) -> Option<Hit> {
        let layout = self.layout(screen, font);
        let on = |rect: [f32; 4]| inside(rect, (at[0] as f64, at[1] as f64));
        match layout.tiles.iter().find(|(_, rect)| on(*rect)) {
            Some((offer, _)) => Some(Hit::Offer(*offer)),
            None if on(layout.share) => Some(Hit::Share),
            None => on(layout.no).then_some(Hit::No),
        }
    }

    /// `pressed`: what the button went down on.
    pub fn draw(&self, c: &mut Canvas, screen: [f32; 4], dim: f32, over: Option<Hit>, pressed: Option<Hit>) {
        let holds = |hit: Hit| pressed == Some(hit) && over == pressed;
        let layout = self.layout(screen, &c.font.clone());
        c.plate("picker.shade", screen, 0.0, with_alpha(Tone::Black.rgba(), dim));
        let card = layout.card;
        surface(c, "picker", card, corner::CARD);
        let (x, inner) = (card[0] + MARGIN, card[2] - 2.0 * MARGIN);
        c.text("picker.title", self.title(), x, card[1] + 22.0, 20.0, 600, 0.0, Tone::Text.rgba());
        c.paragraph("picker.says", self.says(), x, card[1] + 54.0, inner, text::CARD, 400, 18.0, Tone::QuietOver.rgba(), Align::Left);
        if layout.tiles.len() < self.offers.len() {
            let more = format!("{} of {} in sight", layout.tiles.len(), self.offers.len());
            let wide = c.measure(&more, text::NORMAL, 400, 0.0);
            c.text("picker.more", &more, x + inner - wide, card[1] + 27.0, text::NORMAL, 400, 0.0, Tone::QuietOver.rgba());
        }
        for (heading, top) in &layout.headings {
            c.text(&format!("picker.{heading}"), heading, x, *top, text::NORMAL, 600, 0.0, Tone::QuietOver.rgba());
        }
        for (index, tile) in &layout.tiles {
            draw_offer(c, *index, &self.offers[*index], *tile, self.chosen == Some(*index), over == Some(Hit::Offer(*index)));
            if holds(Hit::Offer(*index)) {
                held(c, *tile, corner::PLATE);
            }
        }

        // Without a choice it is only a remark.
        let (share, over_it) = match self.chosen {
            Some(_) => (Button::card(Style::Primary, self.share_label()), over == Some(Hit::Share)),
            None => (Button::card(Style::Text, "Choose one first").round(corner::WORDS), false),
        };
        share.weight(600).draw(c, "picker.share", layout.share, over_it);
        Button::card(Style::Secondary, "Don't share").draw(c, "picker.no", layout.no, over == Some(Hit::No));
        for (hit, rect) in [(Hit::Share, layout.share), (Hit::No, layout.no)] {
            if holds(hit) && (hit == Hit::No || self.chosen.is_some()) {
                held(c, rect, corner::CARD_BUTTON);
            }
        }
        let keys = "Arrows choose · Enter shares · Esc: no";
        if x + c.measure(keys, text::NORMAL, 400, 0.0) < layout.no[0] {
            let (h, _) = spatil_hud::text::css_box(&c.font, text::NORMAL, 400);
            c.text("picker.keys", keys, x, layout.no[1] + (40.0 - h) / 2.0, text::NORMAL, 400, 0.0, Tone::QuietOver.rgba());
        }
    }
}

fn draw_offer(c: &mut Canvas, index: usize, offer: &Offer, tile: [f32; 4], chosen: bool, over: bool) {
    let id = |part: &str| format!("picker.offer.{index}.{part}");
    let [x, y, w, h] = tile;
    let color = match (chosen, over) {
        (true, _) => Tone::Key,
        (false, true) => Tone::OfferHover,
        (false, false) => Tone::Plate,
    };
    choice(c, &id("tile"), tile, color, chosen);
    let room = [x + 10.0, y + 10.0, PICTURE[0], PICTURE[1]];
    if let Some((key, (pw, ph))) = &offer.picture {
        let k = (room[2] / *pw as f32).min(room[3] / *ph as f32);
        let (pw, ph) = ((*pw as f32 * k).round(), (*ph as f32 * k).round());
        c.picture(&id("picture"), key, [(room[0] + (room[2] - pw) / 2.0).round(), (room[1] + (room[3] - ph) / 2.0).round(), pw, ph]);
    }
    let fit = |c: &Canvas, text: &str, size: f32, weight: u16, room: f32| spatil_hud::text::fit(text, &c.font, size, weight, room).0;
    let name = fit(c, &offer.name, text::CARD_QUIET, 500, w - 24.0);
    c.text(&id("name"), &name, x + 12.0, y + THUMB_H + 8.0, text::CARD_QUIET, 500, 0.0, Tone::Text.rgba());
    let about = fit(c, &offer.about, text::ROW, 400, w - 24.0 - if chosen { 26.0 } else { 0.0 });
    c.text(&id("about"), &about, x + 12.0, y + THUMB_H + 28.0, text::ROW, 400, 0.0, Tone::QuietOver.rgba());
    if chosen {
        c.layer();
        let mark = [x + w - 32.0, y + h - 32.0, 22.0, 22.0];
        c.plate(&id("mark"), mark, 11.0, Tone::Text);
        c.icon_in(&id("check"), "check", [mark[0] + 4.0, mark[1] + 4.0, 14.0, 14.0], &[(Tone::Text, Tone::DarkInk), (Tone::AccentLine, Tone::DarkInk)]);
    }
}

#[cfg(test)]
#[path = "tests/picker.rs"]
mod tests;
