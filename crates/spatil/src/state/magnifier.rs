//! The magnifier: how far each screen's picture is enlarged, which part of it you see, and what its label says.

use std::time::{Duration, Instant};

use smithay::utils::{Logical, Point};
use spatil_config::keybindings::MAGNIFIER_KEYS;
use spatil_config::{Action, Magnify};

use crate::outputs::OutputSlot;
use crate::redraw::Next;
use crate::renderer::magnifier::{Glass, Shown, Words};
use crate::state::SpatilState;
use crate::state::window_back::magnifier_plate;

const LARGEST: f64 = 8.0;
/// Less than this can't be seen: it is off.
const LEAST: f64 = 1.01;
/// How quickly it grows and moves over, as a time constant.
const EASE_MS: f64 = 60.0;
/// Close enough to be there, in parts of the screen: under a pixel on any.
const THERE: f64 = 0.0002;
/// How near the edge of what you see the pointer moves it, in parts of that.
const POINTER_MARGIN: f64 = 0.1;
/// The same for where you type: letters come after it.
const TYPING_MARGIN: f64 = 0.25;
const LABEL_TIME: Duration = Duration::from_secs(8);
/// The label's letters, in the shell's units, and how many times as large they are at least and at most.
const LABEL_PX: f32 = 13.0;
const LABEL_LARGER: (f32, f32) = (2.5, 5.0);
/// The widest it gets, and how far it stays from the edge, in parts of the screen.
const LABEL_WIDEST: f32 = 0.92;
const LABEL_EDGE: f32 = 0.05;

/// A place on a screen, in parts of it.
type Part = [f64; 2];

/// What a screen's picture follows.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Aim {
    /// The pointer: it is on the glass where it is on the desktop.
    With(Part),
    /// It stays this far inside what you see.
    Inside(Part, f64),
    /// Nothing on this screen.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    zoom: f64,
    wanted: f64,
    /// The top left corner of what you see.
    corner: Part,
}

impl Default for View {
    fn default() -> Self {
        Self { zoom: 1.0, wanted: 1.0, corner: [0.0; 2] }
    }
}

/// `value`, a step of `dt_ms` nearer to `to`.
fn eased(value: f64, to: f64, dt_ms: f64) -> f64 {
    to + (value - to) * (-dt_ms / EASE_MS).exp()
}

impl View {
    /// Where on the desktop the point `glass` of the screen is.
    fn through(&self, glass: Part) -> Part {
        [0, 1].map(|i| self.corner[i] + glass[i] / self.zoom)
    }

    fn on_glass(&self, at: Part) -> Part {
        [0, 1].map(|i| (at[i] - self.corner[i]) * self.zoom)
    }

    fn held_in(&self, corner: Part) -> Part {
        corner.map(|c| c.clamp(0.0, 1.0 - 1.0 / self.zoom))
    }

    /// Where the corner belongs; `self` has its new zoom already, and the corner that goes with it.
    fn corner_for(&self, aim: Aim) -> Part {
        let corner = match aim {
            Aim::With(at) => at.map(|p| p * (1.0 - 1.0 / self.zoom)),
            Aim::Inside(at, margin) => {
                let (size, margin) = (1.0 / self.zoom, margin / self.zoom);
                [0, 1].map(|i| self.corner[i].max(at[i] + margin - size).min(at[i] - margin))
            }
            Aim::Nothing => self.corner,
        };
        self.held_in(corner)
    }

    /// One step. `glide`: what it follows is somewhere else now, so it moves over. True: not there yet.
    fn step(&mut self, aim: Aim, dt_ms: f64, glide: &mut bool, at_once: bool) -> bool {
        let fixed = match aim {
            Aim::With(at) | Aim::Inside(at, _) => at,
            Aim::Nothing => self.through([0.5; 2]),
        };
        let place = self.on_glass(fixed);
        let far = (self.zoom / self.wanted).ln();
        self.zoom = if at_once || far.abs() < 0.002 { self.wanted } else { self.wanted * eased(far, 0.0, dt_ms).exp() };
        // What you look at stays where it is while the rest grows around it.
        self.corner = self.held_in([0, 1].map(|i| fixed[i] - place[i] / self.zoom));
        let to = self.corner_for(aim);
        if *glide && !at_once {
            self.corner = [0, 1].map(|i| eased(self.corner[i], to[i], dt_ms));
            *glide = (0..2).any(|i| (self.corner[i] - to[i]).abs() > THERE);
        } else {
            *glide = false;
        }
        if !*glide {
            self.corner = to;
        }
        *glide || self.zoom != self.wanted
    }
}

/// `zoom` after one press. Presses land on whole powers of `step`, wherever a wheel left it.
fn pressed(zoom: f64, step: f64, larger: bool) -> f64 {
    let presses = zoom.ln() / step.ln();
    let next = if larger { (presses + 0.01).floor() + 1.0 } else { (presses - 0.01).ceil() - 1.0 };
    sensible(step.powf(next))
}

fn turned(zoom: f64, step: f64, notches: f64) -> f64 {
    let zoom = zoom * step.powf(notches);
    // A finger starts slowly.
    if notches > 0.0 { zoom.min(LARGEST) } else { sensible(zoom) }
}

fn sensible(zoom: f64) -> f64 {
    if zoom < LEAST { 1.0 } else { zoom.min(LARGEST) }
}

/// "2×", "1.25×", "2.44×".
fn in_words(zoom: f64) -> String {
    let number = format!("{zoom:.2}");
    format!("{}\u{d7}", number.trim_end_matches('0').trim_end_matches('.'))
}

fn label_px(zoom: f64) -> f32 {
    LABEL_PX * (zoom as f32).clamp(LABEL_LARGER.0, LABEL_LARGER.1)
}

/// Whether a label so high stays in the half of the screen it is in, with what you look at at `y`.
fn label_low(low: bool, height: f64, y: f64) -> bool {
    let near = height + 2.0 * f64::from(LABEL_EDGE);
    if low { y < 1.0 - near } else { y < near }
}

struct Label {
    lines: Vec<String>,
    until: Instant,
    words: Option<Words>,
    low: bool,
}

impl Label {
    /// In parts of a screen of `size` pixels.
    fn rect(&self, size: (u32, u32)) -> Option<[f32; 4]> {
        let words = self.words.as_ref()?;
        let (w, h) = (words.size.0 as f32 / size.0 as f32, words.size.1 as f32 / size.1 as f32);
        let y = if self.low { 1.0 - LABEL_EDGE - h } else { LABEL_EDGE };
        // On whole pixels, or its letters blur.
        let whole = |part: f32, side: u32| (part * side as f32).round() / side as f32;
        Some([whole((1.0 - w) / 2.0, size.0), whole(y, size.1), w, h])
    }
}

/// A screen whose picture is enlarged. One that isn't has none, and costs nothing.
#[derive(Default)]
pub struct Lens {
    view: View,
    /// You typed since the pointer last moved.
    typing: bool,
    /// What it followed last was where you type.
    followed_typing: bool,
    glide: bool,
    label: Option<Label>,
    glass: Option<Glass>,
}

fn part_of(slot: &OutputSlot, at: Point<f64, Logical>) -> Part {
    let (at, (w, h)) = (slot.local(at), slot.size());
    [at.x / w, at.y / h]
}

impl SpatilState {
    pub(crate) fn lens_at_pointer(&self) -> Option<&Lens> {
        self.outputs.at(self.pointer_location)?.lens.as_ref()
    }

    pub(crate) fn magnify(&mut self, how: Magnify) {
        let step = f64::from(self.config.seeing.magnifier_step);
        match how {
            Magnify::Larger => self.set_zoom(|zoom| pressed(zoom, step, true)),
            Magnify::Smaller => self.set_zoom(|zoom| pressed(zoom, step, false)),
            // Everywhere: on a screen you don't look at, nothing says that it is on.
            Magnify::Off => {
                for lens in self.outputs.iter_mut().filter_map(|slot| slot.lens.as_mut()) {
                    (lens.view.wanted, lens.label) = (1.0, None);
                }
                self.wake("the magnifier");
            }
        }
    }

    pub(crate) fn magnify_by(&mut self, notches: f32) {
        let step = f64::from(self.config.seeing.magnifier_step);
        self.set_zoom(|zoom| turned(zoom, step, f64::from(notches)));
    }

    /// The screen with the pointer.
    fn set_zoom(&mut self, to: impl FnOnce(f64) -> f64) {
        let help = self.magnifier_off_keys().map(|keys| format!("{keys} turns it off"));
        let Some(index) = self.outputs.index_at(self.pointer_location) else { return };
        let Some(slot) = self.outputs.get_mut(index) else { return };
        let wanted = to(slot.lens.as_ref().map_or(1.0, |lens| lens.view.wanted));
        if wanted == 1.0 && slot.lens.is_none() {
            return;
        }
        let lens = slot.lens.get_or_insert_default();
        lens.view.wanted = wanted;
        let low = lens.label.as_ref().map(|label| label.low);
        lens.label = (wanted > 1.0).then(|| Label {
            lines: std::iter::once(format!("Magnifier {}", in_words(wanted))).chain(help).collect(),
            until: Instant::now() + LABEL_TIME,
            words: None,
            low: low.unwrap_or(true),
        });
        self.wake("the magnifier");
    }

    fn magnifier_off_keys(&self) -> Option<String> {
        let off = Action::Magnifier(Magnify::Off);
        if !self.keybindings.values().any(|action| *action == off) {
            return None;
        }
        let usual = MAGNIFIER_KEYS.iter().find(|(_, action)| *action == "magnifier off").map(|(keys, _)| *keys);
        self.keys_for("magnifier off").or(usual).map(str::to_string)
    }

    /// Exactly Super and Alt: with these the wheel is the magnifier's.
    pub(crate) fn magnifier_modifiers(&self) -> bool {
        let Some(keyboard) = self.seat.get_keyboard() else { return false };
        let mods = keyboard.modifier_state();
        mods.logo && mods.alt && !mods.ctrl && !mods.shift
    }

    /// A key went to whatever you type into.
    pub(crate) fn magnifier_typed(&mut self) {
        if !self.config.seeing.magnifier_typing {
            return;
        }
        let mut any = false;
        for lens in self.outputs.iter_mut().filter_map(|slot| slot.lens.as_mut()) {
            (lens.typing, any) = (true, true);
        }
        if any {
            self.wake("the magnifier");
        }
    }

    /// The pointer moved or was pressed: it leads again.
    pub(crate) fn magnifier_pointed(&mut self) {
        let mut any = false;
        for lens in self.outputs.iter_mut().filter_map(|slot| slot.lens.as_mut()) {
            (lens.typing, any) = (false, true);
        }
        if any {
            self.wake("the magnifier");
        }
    }

    /// The place on the desktop that you see at `at` on the glass.
    pub(crate) fn seen_through(&self, at: Point<f64, Logical>) -> Point<f64, Logical> {
        let Some((slot, lens)) = self.outputs.at(at).and_then(|slot| Some((slot, slot.lens.as_ref()?))) else { return at };
        let ([x, y], (w, h)) = (lens.view.through(part_of(slot, at)), slot.size());
        slot.position.to_f64() + Point::from((x * w, y * h))
    }

    /// The same for a pointer that says where it is, not how far it moved. When the picture goes
    /// with the pointer, the two are in one place already.
    pub(crate) fn pointed_through(&self, at: Point<f64, Logical>) -> Point<f64, Logical> {
        if self.config.seeing.follows_at_the_edge() { self.seen_through(at) } else { at }
    }

    /// How many times slower the pointer goes on the desktop, so that it is as quick as ever on the glass.
    pub(crate) fn pointer_slowed(&self) -> f64 {
        self.lens_at_pointer().filter(|_| self.config.seeing.follows_at_the_edge()).map_or(1.0, |lens| lens.view.zoom)
    }

    /// Where you type, as far as the shell or the app says so.
    fn typing_place(&self) -> Option<Point<f64, Logical>> {
        if let Some([x, y, w, h]) = self.shell.typing_at() {
            let slot = self.hud_slot()?;
            let units = slot.shell_scale(self.config.seeing.size) / slot.scale;
            return Some(slot.position.to_f64() + Point::from((f64::from(x + w / 2.0), f64::from(y + h / 2.0))).upscale(units));
        }
        let (surface, caret) = self.ime.typing.place()?;
        let focus = self.seat.get_keyboard()?.current_focus()?;
        if focus != surface {
            return None;
        }
        self.surface_to_screen_point(&surface, caret.loc.to_f64() + Point::from((caret.size.w as f64 / 2.0, caret.size.h as f64 / 2.0)))
    }

    /// Every frame: where each enlarged picture is now.
    pub(crate) fn tick_magnifier(&mut self, dt_ms: f32) -> Next {
        if self.outputs.iter().all(|slot| slot.lens.is_none()) {
            return Next::Rest;
        }
        let (now, at_once) = (Instant::now(), self.config.reduced_motion());
        let (at_the_edge, follows_typing) = (self.config.seeing.follows_at_the_edge(), self.config.seeing.magnifier_typing);
        let pointer = (!self.cursor.touched).then_some(self.pointer_location);
        let index_of = |at: Point<f64, Logical>| crate::outputs::index_at(&self.outputs.rects(), at);
        let (pointed, typed) = (pointer.and_then(index_of), self.typing_place().filter(|_| follows_typing));
        let typed_on = typed.and_then(index_of);
        let mut next = Next::Rest;
        let mut ended = false;
        for (index, slot) in self.outputs.iter_mut().enumerate() {
            let typing = typed.filter(|_| typed_on == Some(index)).map(|at| part_of(slot, at));
            let pointer = pointer.filter(|_| pointed == Some(index)).map(|at| part_of(slot, at));
            let Some(lens) = &mut slot.lens else { continue };
            let typing = typing.filter(|_| lens.typing);
            let aim = match (typing, pointer) {
                (Some(at), _) => Aim::Inside(at, TYPING_MARGIN),
                (None, Some(at)) if at_the_edge => Aim::Inside(at, POINTER_MARGIN),
                (None, Some(at)) => Aim::With(at),
                (None, None) => Aim::Nothing,
            };
            // A line that grows goes over quietly; so does the way back to the pointer.
            lens.glide |= typing.is_some() || lens.followed_typing;
            lens.followed_typing = typing.is_some();
            next = next.or(Next::moving(lens.view.step(aim, f64::from(dt_ms), &mut lens.glide, at_once)));
            if lens.view.wanted == 1.0 && lens.view.zoom == 1.0 {
                (slot.lens, ended) = (None, true);
                continue;
            }
            lens.label.take_if(|label| label.until <= now);
            if let Some(label) = &mut lens.label {
                if label.words.is_none() {
                    let more = self.config.seeing.size * slot.scale as f32;
                    let widest = slot.render_size.0 as f32 * LABEL_WIDEST;
                    let plate = magnifier_plate(&label.lines, &self.config.shell.font, label_px(lens.view.wanted) * more, widest);
                    let gpu = &self.wgpu_state;
                    label.words = Some(gpu.magnifier_pipeline.words(&gpu.device, &gpu.queue, &plate));
                }
                if let (Aim::With(at) | Aim::Inside(at, _), Some(words)) = (aim, &label.words) {
                    label.low = label_low(label.low, f64::from(words.size.1) / f64::from(slot.render_size.1), lens.view.on_glass(at)[1]);
                }
                next = next.or(Next::At(label.until));
            }
        }
        if ended {
            // The screen draws the pointer itself again.
            self.redraw.pointer = true;
        }
        next
    }

    /// What output `index` is drawn into before it is enlarged; None: it isn't.
    pub(crate) fn take_glass(&mut self, index: usize) -> Option<Glass> {
        let slot = self.outputs.get_mut(index)?;
        let size = slot.render_size;
        let kept = slot.lens.as_mut()?.glass.take().filter(|glass| glass.size == size);
        let gpu = &self.wgpu_state;
        Some(kept.unwrap_or_else(|| gpu.magnifier_pipeline.glass(&gpu.device, size)))
    }

    pub(crate) fn show_enlarged(&mut self, index: usize, glass: Glass, view: &wgpu::TextureView) {
        let gpu = &self.wgpu_state;
        let Some(slot) = self.outputs.get_mut(index) else { return };
        let Some(lens) = &mut slot.lens else { return };
        let label = lens.label.as_ref().and_then(|label| Some((label.words.as_ref()?, label.rect(slot.render_size)?)));
        let (corner, size) = (lens.view.corner.map(|c| c as f32), 1.0 / lens.view.zoom as f32);
        let shown = Shown { part: [corner[0], corner[1], size, size], words: label, light: gpu.night_light };
        gpu.magnifier_pipeline.draw(&gpu.device, &gpu.queue, &glass, slot.transform, &shown, view);
        lens.glass = Some(glass);
    }

    pub(crate) fn magnifier_report(&self) -> serde_json::Value {
        let outputs: serde_json::Map<String, serde_json::Value> = self
            .outputs
            .iter()
            .filter_map(|slot| {
                let lens = slot.lens.as_ref()?;
                let (corner, size) = (lens.view.corner, 1.0 / lens.view.zoom);
                let label = lens.label.as_ref().map(|label| {
                    serde_json::json!({ "lines": label.lines, "rect": label.rect(slot.render_size), "px": label_px(lens.view.wanted) })
                });
                let report = serde_json::json!({
                    "zoom": lens.view.zoom,
                    "wanted": lens.view.wanted,
                    "view": [corner[0], corner[1], size, size],
                    "follows": if lens.followed_typing { "typing" } else { "the pointer" },
                    "label": label,
                });
                Some((slot.name().to_string(), report))
            })
            .collect();
        serde_json::json!({ "outputs": outputs })
    }
}

#[cfg(test)]
#[path = "../tests/state/magnifier.rs"]
mod tests;
