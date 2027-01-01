//! The backs of windows: each app's icon and name, drawn once, off the main thread.

use std::collections::HashMap;

use smithay::reexports::calloop::channel::{Event, Sender, channel};
use smithay::reexports::wayland_server::Resource;
use spatil_config::X11_PROGRAM;
use spatil_hud::text;
use spatil_hud::tone::{Edge, Look, Tone};
use spatil_services::apps::{self, Entry, locale};
use spatil_services::running::app_label;
use spatil_services::tray::{TrayPixmap, icon};

use crate::handlers::foreign_toplevel_list::title_and_app_id;
use crate::input::name_handle::Typing;
use crate::scene::components::{Popup, Tethered, Transform, WaylandSurface};
use crate::state::SpatilState;
use crate::state::picks::NoX11;

/// Label pixels per window pixel, so it stays sharp when you stand close.
pub const LABEL_SCALE: u32 = 2;

const ICON: u32 = 96 * LABEL_SCALE;
const GAP: u32 = 18 * LABEL_SCALE;
const TEXT_SIZE: f32 = 26.0 * LABEL_SCALE as f32;
const TEXT_WIDTH: f32 = 460.0 * LABEL_SCALE as f32;
const WEIGHT: u16 = 500;
/// The line under it that says what to do.
const HELP_SIZE: f32 = 18.0 * LABEL_SCALE as f32;
const HELP_GAP: f32 = 8.0 * LABEL_SCALE as f32;
/// A waiting panel's icon, in window pixels.
pub(crate) const WAITING_ICON: u32 = ICON / LABEL_SCALE;
const NO_ICON: &str = "application-x-executable";

/// What a label is drawn for. A window that names no app goes by its title.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct App {
    id: String,
    title: String,
}

#[derive(Default)]
pub struct WindowBacks {
    /// By app; None while it is being drawn.
    labels: HashMap<App, Option<TrayPixmap>>,
    done: Option<Sender<(u32, App, TrayPixmap)>>,
    /// Counts up when they have to be drawn again.
    round: u32,
}

impl SpatilState {
    /// What a person calls the app a window belongs to.
    pub(crate) fn name_of_app(&self, entity: hecs::Entity) -> String {
        let Ok(surface) = self.world.get::<&WaylandSurface>(entity).map(|s| s.surface.clone()) else {
            return String::new();
        };
        let (title, id) = title_and_app_id(&surface);
        let entry = (!id.is_empty()).then(|| apps::find(&id, locale().as_deref())).flatten();
        App { id, title }.name(entry.as_ref())
    }

    /// Every frame: a label for each window newly seen from behind.
    pub(crate) fn tick_window_backs(&mut self) {
        let eyes: Vec<_> = self.outputs.iter().map(|s| cgmath::EuclideanSpace::to_vec(s.camera.eye)).collect();
        let turned: Vec<_> = self
            .world
            .query::<(&Transform, &WaylandSurface)>()
            .without::<&Popup>()
            .without::<&Tethered>()
            .iter()
            .filter(|(entity, (_, surface))| surface.visible && !self.is_raised(*entity) && !self.wgpu_state.has_back(&surface.id))
            .filter(|(_, (transform, _))| {
                let window = spatil_world::landing::Window::drawn(&transform.world_matrix, 1);
                eyes.iter().any(|eye| window.seen_from_behind(*eye))
            })
            .map(|(_, (_, surface))| surface.surface.clone())
            .collect();
        for surface in turned {
            let (title, app_id) = title_and_app_id(&surface);
            let app = App { id: app_id.clone(), title: if app_id.is_empty() { title } else { String::new() } };
            match self.window_backs.labels.get(&app) {
                Some(Some(label)) => self.wgpu_state.set_back(surface.id(), label),
                Some(None) => {}
                None => self.draw_back_label(app),
            }
        }
    }

    /// Draws them again, each when it is next seen: the font, the colours or their size changed.
    pub(crate) fn redraw_window_backs(&mut self) {
        self.window_backs.labels.clear();
        self.window_backs.round += 1;
        self.wgpu_state.forget_backs();
    }

    fn draw_back_label(&mut self, app: App) {
        self.window_backs.labels.insert(app.clone(), None);
        let Some(done) = self.back_labels_done() else { return };
        let (font, look) = (self.config.shell.font.clone(), Look::worn());
        let (larger, round) = (self.config.seeing.size, self.window_backs.round);
        let spawned = std::thread::Builder::new().name("spatil-window-back".into()).spawn(move || {
            look.wear();
            let label = label(&app, &font, larger);
            let _ = done.send((round, app, label));
        });
        if let Err(err) = spawned {
            tracing::warn!("no thread to draw a window's back: {err}");
        }
    }

    fn back_labels_done(&mut self) -> Option<Sender<(u32, App, TrayPixmap)>> {
        if self.window_backs.done.is_none() {
            let (tx, rx) = channel();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
                state.wake("the back of a window");
                if let Event::Msg((round, app, label)) = event
                    && round == state.window_backs.round
                {
                    state.window_backs.labels.insert(app, Some(label));
                }
            });
            if let Err(err) = inserted {
                tracing::warn!("window backs stay plain: {err}");
                return None;
            }
            self.window_backs.done = Some(tx);
        }
        self.window_backs.done.clone()
    }
}

impl App {
    fn name(&self, entry: Option<&Entry>) -> String {
        match (entry.and_then(|e| e.name.clone()), self.id.as_str(), self.title.as_str()) {
            (Some(name), ..) => name,
            (None, "", "") => "A window".to_string(),
            (None, "", title) => title.to_string(),
            (None, id, _) => app_label(Some(id)),
        }
    }
}

fn label(app: &App, font: &str, larger: f32) -> TrayPixmap {
    let size = (ICON as f32 * larger).round() as u32;
    let entry = (!app.id.is_empty()).then(|| apps::find(&app.id, locale().as_deref())).flatten();
    let name = app.name(entry.as_ref());
    let icon = entry
        .and_then(|e| e.icon)
        .and_then(|name| icon::icon_fitted(&name, size))
        .or_else(|| icon::icon_fitted(&app.id, size))
        .or_else(|| icon::icon_fitted(NO_ICON, size));
    label_with(icon.as_ref(), &name, font, larger)
}

fn label_with(icon: Option<&TrayPixmap>, words: &str, font: &str, larger: f32) -> TrayPixmap {
    text::ensure_fonts();
    let size = TEXT_SIZE * larger;
    let (words, _) = text::fit(words, font, size, WEIGHT, TEXT_WIDTH * larger);
    let text_height = text::css_box(font, size, WEIGHT).0;
    compose(icon, &text::shape(&words, font, size, WEIGHT), text_height.ceil() as u32, (GAP as f32 * larger).round() as u32)
}

/// What a waiting panel says about its app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Says {
    Opening,
    DidNotOpen,
    NeedsX11 { why: NoX11, program: Option<String> },
}

impl Says {
    pub(crate) fn about(&self, name: &str) -> String {
        match self {
            Self::Opening => format!("Opening {name}"),
            Self::DidNotOpen => format!("{name} didn\u{2019}t open"),
            Self::NeedsX11 { .. } => format!("{name} needs X11"),
        }
    }

    /// What can be done about it.
    pub(crate) fn help(&self) -> Option<String> {
        let Self::NeedsX11 { why, program } = self else { return None };
        let program = program.as_deref().unwrap_or(X11_PROGRAM);
        let file = program.rsplit('/').next().unwrap_or(program);
        Some(match why {
            NoX11::Off => "X11 is switched off in your settings".into(),
            NoX11::Missing if program.contains('/') => format!("{file} isn\u{2019}t where your settings say"),
            NoX11::Missing => format!("Install {program} to use it"),
            NoX11::TooOld => format!("{file} is too old"),
        })
    }
}

/// What stands in an app's place until its window comes, or for a moment once it hasn't. `scale` is
/// label pixels to one of the window's: as many as the screen has.
pub(crate) fn waiting_label(name: &str, icon: &str, says: &Says, font: &str, scale: f32) -> TrayPixmap {
    let (size, larger) = ((WAITING_ICON as f32 * scale).round() as u32, scale / LABEL_SCALE as f32);
    let mut icon = icon::icon_fitted(icon, size).or_else(|| icon::icon_fitted(NO_ICON, size));
    if *says == Says::Opening {
        return label_with(icon.as_ref(), &says.about(name), font, larger);
    }
    if let Some(icon) = icon.as_mut() {
        icon.bgra.iter_mut().for_each(|c| *c = (*c as u16 * 2 / 5) as u8);
    }
    let label = label_with(icon.as_ref(), &says.about(name), font, larger);
    let Some(help) = says.help() else { return label };
    let size = HELP_SIZE * larger;
    let (help, _) = text::fit(&help, font, size, WEIGHT, TEXT_WIDTH * larger);
    stacked(&label, &line(&help, font, size, WEIGHT), (HELP_GAP * larger).round() as u32)
}

/// One picture centred so far under another.
fn stacked(top: &TrayPixmap, bottom: &TrayPixmap, gap: u32) -> TrayPixmap {
    let (width, height) = (top.width.max(bottom.width), top.height + gap + bottom.height);
    let mut out = TrayPixmap { width, height, bgra: vec![0; (width * height * 4) as usize] };
    for (part, down) in [(top, 0), (bottom, top.height + gap)] {
        let left = (width - part.width) / 2;
        for (i, px) in part.bgra.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i as u32 % part.width, i as u32 / part.width);
            over(&mut out, (left + x) as i32, (down + y) as i32, *px);
        }
    }
    out
}

/// One line of text on nothing.
pub(crate) fn line(text: &str, font: &str, size: f32, weight: u16) -> TrayPixmap {
    let height = text::css_box(font, size, weight).0;
    compose(None, &text::shape(text, font, size, weight), height.ceil() as u32, 0)
}

/// A window's name on a dark plate, `LABEL_SCALE` pixels to one of the screen's.
pub(crate) fn name_plate(name: &str, font: &str, larger: f32) -> TrayPixmap {
    let px = |side: f32| side * LABEL_SCALE as f32 * larger;
    let (size, widest) = (px(15.0), px(320.0));
    let more = Look::worn().more;
    text::ensure_fonts();
    let (name, _) = text::fit(name, font, size, WEIGHT, widest);
    let words = line(&name, font, size, WEIGHT);
    let (solid, rim) = if more { (1.0, px(Edge::Plain.width())) } else { (225.0 / 255.0, 0.0) };
    plate(&words, (px(14.0), px(7.0)), px(10.0), solid, rim)
}

/// What the magnifier says, in letters `px` high, or as high as fits in `widest` pixels.
pub(crate) fn magnifier_plate(lines: &[String], font: &str, px: f32, widest: f32) -> TrayPixmap {
    text::ensure_fonts();
    let pad = (1.2, 0.7);
    let wide = lines.iter().map(|line| text::measure(line, font, px, WEIGHT)).fold(0.0, f32::max) + 2.0 * pad.0 * px;
    let px = px * (widest / wide).min(1.0);
    let words = lines.iter().map(|words| line(words, font, px, WEIGHT)).reduce(|top, under| stacked(&top, &under, (px * 0.2) as u32));
    let words = words.unwrap_or_else(|| line("", font, px, WEIGHT));
    plate(&words, (pad.0 * px, pad.1 * px), px * 0.8, 1.0, (px * 0.1).max(Edge::Plain.width()))
}

/// `words` on a dark plate with round corners, `solid` of it, with a rim so wide.
fn plate(words: &TrayPixmap, pad: (f32, f32), round: f32, solid: f32, rim: f32) -> TrayPixmap {
    let pad = (pad.0.round() as u32, pad.1.round() as u32);
    let (width, height) = (words.width + 2 * pad.0, words.height + 2 * pad.1);
    let radius = (height as f32 / 2.0).min(round);
    let mut out = TrayPixmap { width, height, bgra: vec![0; (width * height * 4) as usize] };
    let (fill, edge) = (Tone::NamePlate.bgr(), Tone::Edge.bgr());
    for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
        let past = |at: u32, side: u32| ((at as f32 + 0.5 - side as f32 / 2.0).abs() - side as f32 / 2.0 + radius).max(0.0);
        let inside = radius + 0.5 - past(x, width).hypot(past(y, height));
        let covered = inside.clamp(0.0, 1.0) * solid;
        let on_rim = 1.0 - (inside - rim).clamp(0.0, 1.0);
        let [b, g, r] = [0, 1, 2].map(|i| {
            let colour = if rim > 0.0 { fill[i] as f32 + (edge[i] as f32 - fill[i] as f32) * on_rim } else { fill[i] as f32 };
            (colour * covered) as u8
        });
        over(&mut out, x as i32, y as i32, [b, g, r, (covered * 255.0) as u8]);
    }
    for (i, px) in words.bgra.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i as u32 % words.width, i as u32 / words.width);
        over(&mut out, (pad.0 + x) as i32, (pad.1 + y) as i32, *px);
    }
    out
}

/// One line of text while it is being typed: with a caret, or all of it marked.
pub(crate) fn typed_line(text: &str, typing: &Typing, font: &str, size: f32, weight: u16) -> TrayPixmap {
    const CARET: i32 = 4;
    let glyphs = line(text, font, size, weight);
    let before: String = text.chars().take(typing.caret).collect();
    let caret = text::measure(&before, font, size, weight).round() as i32;
    let width = glyphs.width.max(caret as u32) + 2 * CARET as u32;
    let mut out = TrayPixmap { width, height: glyphs.height, bgra: vec![0; (width * glyphs.height * 4) as usize] };
    let [b, g, r] = Tone::Text.bgr();
    let mut bar = |from: i32, to: i32, alpha: u8| {
        let px = [b, g, r, 255].map(|c| (c as u16 * alpha as u16 / 255) as u8);
        for (x, y) in (from..to).flat_map(|x| (0..glyphs.height as i32).map(move |y| (x, y))) {
            over(&mut out, x, y, px);
        }
    };
    if typing.selected {
        bar(CARET, CARET + glyphs.width as i32, 60);
    } else {
        bar(CARET + caret, 2 * CARET + caret, 255);
    }
    for (i, px) in glyphs.bgra.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i as u32 % glyphs.width, i as u32 / glyphs.width);
        over(&mut out, CARET + x as i32, y as i32, *px);
    }
    out
}

/// The icon with the name centred so far under it, as premultiplied BGRA.
fn compose(icon: Option<&TrayPixmap>, name: &text::ShapedText, text_h: u32, gap: u32) -> TrayPixmap {
    let icon_size = icon.map_or((0, 0), |i| (i.width, i.height + gap));
    let text_w = name.width.ceil() as u32;
    let (width, height) = (icon_size.0.max(text_w).max(1), icon_size.1 + text_h);
    let mut out = TrayPixmap { width, height, bgra: vec![0; (width * height * 4) as usize] };
    if let Some(icon) = icon {
        let left = (width - icon.width) as i32 / 2;
        for (i, px) in icon.bgra.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i as u32 % icon.width, i as u32 / icon.width);
            over(&mut out, left + x as i32, y as i32, [px[0], px[1], px[2], px[3]]);
        }
    }
    let (left, baseline) = ((width - text_w) as i32 / 2, icon_size.1 as i32 + name.ascent.round() as i32);
    glyphs_over(&mut out, name, left, baseline, Tone::Text.bgr());
    out
}

/// Words in `ink`, from `left` along `baseline`.
pub(crate) fn words_over(out: &mut TrayPixmap, text: &text::ShapedText, left: i32, baseline: i32, ink: Tone) {
    glyphs_over(out, text, left, baseline, ink.bgr());
}

fn glyphs_over(out: &mut TrayPixmap, text: &text::ShapedText, left: i32, baseline: i32, ink: [u8; 3]) {
    for glyph in &text.glyphs {
        let Some(image) = text::rasterize(glyph.key) else { continue };
        for (i, px) in image.rgba.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i as u32 % image.width, i as u32 / image.width);
            let [b, g, r] = if image.color { [px[2], px[1], px[0]] } else { ink };
            let premultiplied = |c: u8| (c as u16 * px[3] as u16 / 255) as u8;
            over(
                out,
                left + glyph.x + image.left + x as i32,
                baseline + glyph.y - image.top + y as i32,
                [premultiplied(b), premultiplied(g), premultiplied(r), px[3]],
            );
        }
    }
}

fn over(out: &mut TrayPixmap, x: i32, y: i32, px: [u8; 4]) {
    if x < 0 || y < 0 || x >= out.width as i32 || y >= out.height as i32 {
        return;
    }
    let at = ((y as u32 * out.width + x as u32) * 4) as usize;
    for (under, top) in out.bgra[at..at + 4].iter_mut().zip(px) {
        *under = top.saturating_add((*under as u16 * (255 - px[3] as u16) / 255) as u8);
    }
}

#[cfg(test)]
#[path = "../tests/state/window_back.rs"]
mod tests;
