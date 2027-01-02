//! What lies over the whole screen while you choose what to capture: an area's edge, and the keys.

use spatil_hud::canvas::Canvas;
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::tone::{Edge, Look, Tone};
use spatil_hud::widgets::with_alpha;
use spatil_hud::size::{corner, text};

use crate::geom::Rect;

pub(crate) const INK: Tone = Tone::Text;
pub(crate) const QUIET: Tone = Tone::QuietOver;
const SURFACE: Tone = Tone::Card;
pub(crate) const KEY: Tone = Tone::Key;

/// The area's edge, and the dark line round it that keeps it visible on white.
const EDGE: f32 = 2.0;
const HALO: f32 = 1.0;
/// The marks at its corners and in the middle of its sides, to drag it by.
const CORNER: f32 = 22.0;
const SIDE: f32 = 26.0;
const MARK: f32 = 5.0;
/// Between the area and its size.
const NEAR: f32 = 12.0;
const LABEL_H: f32 = 30.0;

/// Between the row of keys and the bottom of the screen.
const LOW: f32 = 40.0;
const ROW_H: f32 = 48.0;
/// Between two lines of keys.
const LINE_H: f32 = 32.0;
const PAD: f32 = 18.0;
const TEXT: f32 = text::CARD;
const CAP: f32 = text::ROW;
const CAP_H: f32 = 24.0;

/// Where the size stands: under the area, else over it, else inside at the bottom.
pub fn size_spot(area: [f32; 4], label: [f32; 2], screen: [f32; 4]) -> [f32; 2] {
    let [x, y, w, h] = area;
    let left = (x + (w - label[0]) / 2.0).clamp(screen[0] + NEAR, (screen[0] + screen[2] - label[0] - NEAR).max(screen[0] + NEAR));
    let under = y + h + NEAR;
    let over = y - NEAR - label[1];
    let top = if under + label[1] + NEAR <= screen[1] + screen[3] {
        under
    } else if over >= screen[1] + NEAR {
        over
    } else {
        y + h - NEAR - label[1]
    };
    [left.round(), top.round()]
}

/// The screen darker except for `area`, which is `pixels` large.
pub fn draw_area(c: &mut Canvas, screen: [f32; 4], area: [f32; 4], pixels: (u32, u32), dim: f32, accent: [f32; 4]) {
    let [x, y, w, h] = area;
    // One shape, as wide as the screen: four plates would show light seams where they meet.
    let wide = screen[2] + screen[3];
    let shade = with_alpha(Tone::Black.rgba(), dim);
    let beyond = [x - wide, y - wide, w + 2.0 * wide, h + 2.0 * wide];
    c.panel("area.shade", "outline", PanelInstance::outline(beyond, 0.0, wide, shade), None);
    // Outside the area, so nothing of it is covered, except where the screen ends.
    let around = |by: f32| {
        let (l, t) = ((x - by).max(screen[0]), (y - by).max(screen[1]));
        let (r, b) = ((x + w + by).min(screen[0] + screen[2]), (y + h + by).min(screen[1] + screen[3]));
        [l, t, r - l, b - t]
    };
    let dark = with_alpha(Tone::Black.rgba(), 0.6);
    c.panel("area.halo", "outline", PanelInstance::outline(around(EDGE + HALO), 0.0, HALO, dark), None);
    c.panel("area.edge", "outline", PanelInstance::outline(around(EDGE), 0.0, EDGE, accent), Some(accent));

    let marks = |thick: f32, long: f32| {
        let [l, t, fw, fh] = around(thick);
        let (r, b) = (l + fw - thick, t + fh - thick);
        let (mx, my) = (x + (w - SIDE) / 2.0, y + (h - SIDE) / 2.0);
        let mut all = vec![
            [l, t, long, thick], [l, t, thick, long],
            [r + thick - long, t, long, thick], [r, t, thick, long],
            [l, b, long, thick], [l, b + thick - long, thick, long],
            [r + thick - long, b, long, thick], [r, b + thick - long, thick, long],
        ];
        if w > 4.0 * SIDE {
            all.extend([[mx, t, SIDE, thick], [mx, b, SIDE, thick]]);
        }
        if h > 4.0 * SIDE {
            all.extend([[l, my, thick, SIDE], [r, my, thick, SIDE]]);
        }
        all
    };
    let long = CORNER.min(w / 2.0).min(h / 2.0).max(MARK * 2.0);
    for (i, [mx, my, mw, mh]) in marks(MARK, long).into_iter().enumerate() {
        c.plate(&format!("area.mark.{i}.halo"), [mx - HALO, my - HALO, mw + 2.0 * HALO, mh + 2.0 * HALO], 1.5, dark);
    }
    for (i, rect) in marks(MARK, long).into_iter().enumerate() {
        c.plate(&format!("area.mark.{i}"), rect, 1.0, INK);
    }

    c.layer();
    let label = format!("{} × {}", pixels.0, pixels.1);
    let text = c.measure(&label, TEXT, 600, 0.0);
    let size = [text + 2.0 * 12.0, LABEL_H];
    let [lx, ly] = size_spot(area, size, screen);
    surface(c, "area.size", [lx, ly, size[0], size[1]], 8.0);
    let (box_h, _) = spatil_hud::text::css_box(&c.font, TEXT, 600);
    c.text("area.size.text", &label, lx + 12.0, ly + (LABEL_H - box_h) / 2.0, TEXT, 600, 0.0, INK.rgba());
}

pub(crate) fn surface(c: &mut Canvas, id: &str, rect: [f32; 4], radius: f32) {
    let shadow = PanelInstance::shadow(rect, radius, 0.0, 6.0, 20.0, with_alpha(Tone::Black.rgba(), 0.45));
    c.panel(&format!("{id}.shadow"), "shadow", shadow, None);
    c.plate(id, rect, radius, SURFACE);
    if Look::worn().more {
        return c.edge(rect, radius, Edge::Plain);
    }
    let ring = with_alpha(Tone::White.rgba(), 0.10);
    c.panel(&format!("{id}.ring"), "outline", PanelInstance::outline(rect, radius, 1.0, ring), None);
}

/// Where the keys go: near the bottom of the screen, or near its top when what you're choosing is
/// under them there and not up there.
pub fn keys_spot(size: [f32; 2], screen: [f32; 4], clear_of: Option<[f32; 4]>) -> [f32; 2] {
    let x = (screen[0] + (screen[2] - size[0]) / 2.0).round();
    let low = (screen[1] + screen[3] - LOW - size[1]).round();
    let high = screen[1] + LOW;
    // With the size that stands beside it.
    let around = NEAR + LABEL_H + NEAR;
    let covers = |y: f32| {
        clear_of.is_some_and(|[ax, ay, aw, ah]| {
            x < ax + aw && ax < x + size[0] && y < ay + ah + around && ay - around < y + size[1]
        })
    };
    [x, if covers(low) && !covers(high) { high } else { low }]
}

/// Near the bottom of the screen: what you're choosing, and what each key does, on as many lines
/// as the screen needs. `clear_of` is what they shouldn't cover.
pub fn draw_keys(c: &mut Canvas, screen: [f32; 4], what: &str, keys: &[(&str, &str)], clear_of: Option<[f32; 4]>) {
    const GAP: f32 = 20.0;
    let cap_w = |c: &Canvas, key: &str| (c.measure(key, CAP, 600, 0.0) + 16.0).max(CAP_H);
    let title = c.measure(what, TEXT, 600, 0.0);
    let widths: Vec<f32> = keys.iter().map(|(key, does)| GAP + cap_w(c, key) + 8.0 + c.measure(does, TEXT, 400, 0.0)).collect();
    let room = screen[2] - 2.0 * LOW - 2.0 * PAD;
    // Each key's line, and how far along it it starts.
    let (mut line, mut at, mut widest) = (0, title, title);
    let mut places = Vec::new();
    for width in &widths {
        if at + width > room && at > title {
            (line, at) = (line + 1, title);
        }
        places.push((line, at));
        at += width;
        widest = widest.max(at);
    }
    let size = [PAD * 2.0 + widest, ROW_H + LINE_H * line as f32];
    let [x, y] = keys_spot(size, screen, clear_of);
    c.layer();
    surface(c, "keys", [x, y, size[0], size[1]], 14.0);
    let (title_h, _) = spatil_hud::text::css_box(&c.font, TEXT, 600);
    let (cap_h, _) = spatil_hud::text::css_box(&c.font, CAP, 600);
    let middle = |line: usize, h: f32| y + LINE_H * line as f32 + (ROW_H - h) / 2.0;
    c.text("keys.what", what, x + PAD, middle(0, title_h), TEXT, 600, 0.0, INK.rgba());
    for (i, ((key, does), (line, start))) in keys.iter().zip(places).enumerate() {
        let mut at = x + PAD + start + GAP;
        let cap = cap_w(c, key);
        c.plate(&format!("keys.{i}.cap"), [at, middle(line, CAP_H), cap, CAP_H], corner::CAP, KEY);
        let text = c.measure(key, CAP, 600, 0.0);
        c.text(&format!("keys.{i}.key"), key, at + (cap - text) / 2.0, middle(line, cap_h), CAP, 600, 0.0, INK.rgba());
        at += cap + 8.0;
        c.text(&format!("keys.{i}.does"), does, at, middle(line, title_h), TEXT, 400, 0.0, QUIET.rgba());
    }
}

/// The seconds until the picture, where the orb is.
pub fn draw_count(c: &mut Canvas, orb: Rect, left: u32) {
    let [x, y, w, h] = orb.to_f32();
    c.layer();
    surface(c, "count", [x, y, w, h], w / 2.0);
    let (label, size) = (left.to_string(), w * 0.5);
    let (box_h, _) = spatil_hud::text::css_box(&c.font, size, 600);
    let text = c.measure(&label, size, 600, 0.0);
    c.text("count.text", &label, x + (w - text) / 2.0, y + (h - box_h) / 2.0, size, 600, 0.0, INK.rgba());
}

#[cfg(test)]
#[path = "tests/choosing.rs"]
mod tests;
