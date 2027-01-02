//! Choosing with the whole screen: what a picture is of, or what an app may see. And counting down.

use std::time::{Duration, Instant};

use smithay::backend::input::ButtonState;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::input::pointer::{CursorIcon, MotionEvent};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use spatil_config::keybindings::Shot as Key;
use spatil_config::{CaptureState, SessionState};
use spatil_shell::choosing::{draw_area, draw_count, draw_keys};
use spatil_shell::picker::{Hit, Way};
use spatil_shell::sample::{CaptureTarget, Sound};
use spatil_hud::canvas::Canvas;
use spatil_hud::render::HudContents;

use super::area::{Area, Arrow, Sides};
use super::recording::{Of as Recorded, Take};
use super::sharing::Share;
use super::shots::{Of, Shot};
use crate::input::drag::BTN_LEFT;
use crate::outputs::OutputSlot;
use crate::scene::components::WaylandSurface;
use crate::redraw::Next;
use crate::state::SpatilState;
use crate::state::switching::{Between, Stop};

/// How near an edge is held, in logical pixels, and how far a click may wander.
const REACH: f64 = 10.0;
const SLACK: f64 = 4.0;

pub(crate) const AREA_KEYS: &[(&str, &str)] =
    &[("Drag", "a new box"), ("Arrows", "move"), ("Shift + arrows", "size"), ("Enter or click", "take it"), ("Esc", "cancel")];
const ASKS: &str = "Spatil is asking for a password";
const AREA_TO_RECORD: &[(&str, &str)] =
    &[("Drag", "a new box"), ("Arrows", "move"), ("Shift + arrows", "size"), ("Enter or click", "record it"), ("Esc", "cancel")];
const POINT_TO_RECORD: &[(&str, &str)] = &[("Click", "record it"), ("Tab", "the next one"), ("Enter", "record the lit one"), ("Esc", "cancel")];
pub(crate) const POINT_KEYS: &[(&str, &str)] = &[("Click", "take it"), ("Tab", "the next one"), ("Enter", "take the lit one"), ("Esc", "cancel")];

/// What it is chosen for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Purpose {
    /// `copy`: onto the clipboard too.
    Picture { copy: bool },
    Record { sound: Sound, by_key: bool },
}

/// A picture or a recording someone asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub target: CaptureTarget,
    pub delay: Duration,
    pub cursor: bool,
    pub purpose: Purpose,
}

/// A screen as it was when you asked for a piece of it.
pub struct Frozen {
    pub plain: wgpu::Texture,
    pub with_cursor: Option<wgpu::Texture>,
}

pub(super) enum What {
    Area { frozen: Box<Frozen>, area: Area, wanted: Wanted },
    Between { between: Between, wanted: Wanted },
    /// What an app may see.
    Share(Box<Share>),
}

/// Choosing: every key and the pointer are for it.
pub struct Choosing {
    /// The screen it is on.
    pub(super) output: String,
    pub(super) what: What,
    /// Pressed since it began: their releases are nobody else's.
    buttons: Vec<u32>,
    repeat: Option<Repeat>,
    /// Where the pointer last chose something: the view moving under it chooses nothing.
    pointed: Point<f64, Logical>,
}

struct Repeat {
    code: u32,
    sym: Keysym,
    mods: ModifiersState,
    next: Instant,
}

enum Then {
    Take(Shot),
    Record(Take),
    Freeze { output: String, wanted: Wanted },
}

pub struct Counting {
    until: Instant,
    /// There is a delay to count.
    counts: bool,
    then: Then,
}

#[derive(Default)]
pub struct Asking {
    pub(super) choosing: Option<Choosing>,
    counting: Option<Counting>,
    /// An area is wanted of this screen's next frame.
    freeze: Option<(String, Wanted)>,
    pub last_area: Option<[u32; 4]>,
}

impl Asking {
    pub(super) fn waits_for_a_frame(&self) -> bool {
        self.freeze.is_some()
    }
}

/// The numbers a count shows: 3, 2, 1.
fn seconds_left(left: Duration) -> u32 {
    left.as_secs_f32().ceil().max(1.0) as u32
}

fn resize_cursor(sides: Sides) -> CursorIcon {
    match (sides.left, sides.right, sides.top, sides.bottom) {
        (true, _, true, _) | (_, true, _, true) => CursorIcon::NwseResize,
        (true, _, _, true) | (_, true, true, _) => CursorIcon::NeswResize,
        (true, ..) | (_, true, ..) => CursorIcon::EwResize,
        (_, _, true, _) | (_, _, _, true) => CursorIcon::NsResize,
        _ => CursorIcon::Crosshair,
    }
}

impl SpatilState {
    /// One of the picture keys: as the panel was last set, but at once.
    pub(crate) fn capture_key(&mut self, key: Key) {
        let set = &self.shell.capture;
        let (cursor, copy) = (set.cursor, set.clipboard);
        let Some(here) = self.outputs.at(self.pointer_location).or(self.outputs.primary()).map(|slot| slot.name().to_string()) else {
            return;
        };
        let of = match key {
            Key::Area => {
                return self.want_picture(Wanted { target: CaptureTarget::Area, delay: Duration::ZERO, cursor, purpose: Purpose::Picture { copy } });
            }
            Key::View => Ok(Of::Screen(here)),
            Key::Window => {
                let window = self.focused_entity().and_then(|window| self.world.get::<&WaylandSurface>(window).ok().map(|w| w.id.clone()));
                window.map(Of::Window).ok_or("no window is in use")
            }
            Key::Workspace => self.village_here().map(|number| Of::Workspace { number, output: here }).ok_or("you are in no workspace"),
        };
        match of {
            Ok(of) => self.take_shot(Shot { of, cursor, copy }),
            Err(why) => self.shot_failed(why.into()),
        }
    }

    /// Takes the picture, once it is chosen and the delay is over. It takes the place of one that
    /// was still being chosen or counted.
    pub(crate) fn want_picture(&mut self, wanted: Wanted) {
        if let Err(why) = self.may_capture() {
            return match wanted.purpose {
                Purpose::Picture { .. } => self.shot_failed(why),
                Purpose::Record { .. } => self.recording_failed(&why),
            };
        }
        if self.shell.password.out() && wanted.target != CaptureTarget::View {
            return match wanted.purpose {
                Purpose::Picture { .. } => self.shot_failed(ASKS.into()),
                Purpose::Record { .. } => self.recording_failed(ASKS),
            };
        }
        self.stop_choosing();
        // Not in the middle of a drag, nor of Alt+Tab.
        if self.handling_a_window() {
            return;
        }
        let Some(output) = self.outputs.at(self.pointer_location).or(self.outputs.primary()).map(|slot| slot.name().to_string()) else {
            return;
        };
        let between = match wanted.target {
            CaptureTarget::View => {
                let then = match wanted.purpose {
                    Purpose::Picture { copy } => Then::Take(Shot { of: Of::Screen(output), cursor: wanted.cursor, copy }),
                    Purpose::Record { sound, by_key } => {
                        Then::Record(Take { of: Recorded::Screen(output), cursor: wanted.cursor, sound, by_key })
                    }
                };
                return self.after(wanted.delay, then);
            }
            // The picture shows what was there after the delay; a recording begins after it.
            CaptureTarget::Area if matches!(wanted.purpose, Purpose::Record { .. }) => {
                return self.after(Duration::ZERO, Then::Freeze { output, wanted });
            }
            CaptureTarget::Area => return self.after(wanted.delay, Then::Freeze { output, wanted }),
            CaptureTarget::Window => Between::Windows,
            CaptureTarget::Workspace => Between::Workspaces,
        };
        if !self.begin_picking(between) {
            let hint = if between == Between::Windows { "There is no window yet" } else { "There is no workspace yet" };
            return self.shell.show_hint(hint);
        }
        self.begin_choosing(output, What::Between { between, wanted });
    }

    fn after(&mut self, delay: Duration, then: Then) {
        self.capture.asking.counting = Some(Counting { until: Instant::now() + delay, counts: !delay.is_zero(), then });
        if delay.is_zero() {
            let _ = self.count_down();
        }
    }

    fn count_down(&mut self) -> Next {
        // A recording of the screen begins once the card is out of it.
        let card = self.shell.card_rect().is_some();
        let due = |c: &mut Counting| c.until <= Instant::now() && !(card && matches!(c.then, Then::Record(_)));
        let Some(counting) = self.capture.asking.counting.take_if(due) else {
            // Once a second, for the number.
            return Next::at(self.capture.asking.counting.as_ref().map(|c| {
                let left = c.until.saturating_duration_since(Instant::now());
                Instant::now() + Duration::from_nanos(u64::from(left.subsec_nanos())).max(Duration::from_millis(1))
            }));
        };
        match counting.then {
            Then::Take(shot) => self.take_shot(shot),
            Then::Record(take) => self.start_recording(take),
            Then::Freeze { output, wanted } => self.capture.asking.freeze = Some((output, wanted)),
        }
        Next::Now
    }

    /// With a frame: takes the picture an area will be cut from. True: it did.
    pub(super) fn freeze_a_screen(&mut self) -> bool {
        let Some((output, wanted)) = self.capture.asking.freeze.take() else { return false };
        if let Err(why) = self.may_capture() {
            self.shot_failed(why);
            return false;
        }
        if self.shell.password.out() {
            self.shot_failed(ASKS.into());
            return false;
        }
        let Some(index) = self.outputs.index_of(&output).filter(|_| !self.handling_a_window()) else { return false };
        let size = self.outputs.get(index).map(|slot| slot.render_size).unwrap_or_default();
        let mut picture = |cursor: bool| {
            let texture = self.capture.orders.blank(&self.wgpu_state, size);
            self.draw_bare(index, &texture.create_view(&wgpu::TextureViewDescriptor::default()), cursor);
            texture
        };
        let frozen = Frozen { plain: picture(false), with_cursor: wanted.cursor.then(|| picture(true)) };
        self.wgpu_state.frozen = Some((output.clone(), frozen.plain.clone()));
        let area = Area::new(size, self.capture.asking.last_area);
        self.begin_choosing(output, What::Area { frozen: Box::new(frozen), area, wanted });
        true
    }

    pub(super) fn begin_choosing(&mut self, output: String, what: What) {
        if self.shell.drawer.out() {
            self.drop_drawer();
        }
        self.shell_do(|f| {
            let _ = f.close_menu();
            f.close_orb();
            f.pointer_hover(spatil_shell::geom::Point { x: -1.0e6, y: -1.0e6 });
        });
        self.release_pointer_constraint();
        let pointed = self.pointer_location;
        self.capture.asking.choosing = Some(Choosing { output, what, buttons: Vec::new(), repeat: None, pointed });
        self.sync_hud();
        self.shell_facts();
        self.point_nowhere();
    }

    /// No app has the pointer while you choose.
    fn point_nowhere(&mut self) {
        self.cursor.hud_hover = false;
        self.point_at_name(true);
        self.move_hw_cursor();
        let Some(pointer) = self.seat.get_pointer() else { return };
        let (location, serial, time) = (self.pointer_location, SERIAL_COUNTER.next_serial(), self.input_time());
        pointer.motion(self, None, &MotionEvent { location, serial, time });
        pointer.frame(self);
    }

    pub(crate) fn choosing_a_picture(&self) -> bool {
        self.capture.asking.choosing.is_some()
    }

    /// The screen you're choosing on.
    pub(crate) fn choosing_slot(&self) -> Option<&OutputSlot> {
        self.outputs.by_name(&self.capture.asking.choosing.as_ref()?.output)
    }

    /// Ends choosing and counting, with no picture.
    pub(crate) fn stop_choosing(&mut self) {
        self.capture.asking.counting = None;
        self.capture.asking.freeze = None;
        if let Some(Choosing { what: What::Share(share), .. }) = self.end_choosing() {
            self.answer_share(*share, false);
        }
    }

    pub(super) fn end_choosing(&mut self) -> Option<Choosing> {
        let choosing = self.capture.asking.choosing.take()?;
        self.wgpu_state.frozen = None;
        if matches!(choosing.what, What::Between { .. }) {
            self.finish_switch(false);
        }
        self.sync_hud();
        self.shell_facts();
        // A key that went down here must not come up in an app.
        if !self.session_locked() {
            self.point_if_still();
        }
        Some(choosing)
    }

    fn take_chosen(&mut self) {
        let stop = self.picked();
        let Some(Choosing { output, what, .. }) = self.end_choosing() else { return };
        let (of, Wanted { cursor, purpose, delay, .. }) = match what {
            What::Share(share) => return self.answer_share(*share, true),
            What::Area { frozen, area, wanted } => {
                self.capture.asking.last_area = Some(area.rect);
                let mut state = SessionState::load();
                state.capture.area = Some(area.rect);
                state.save();
                let cursor = wanted.cursor;
                return match wanted.purpose {
                    Purpose::Picture { copy } => {
                        let of = frozen.with_cursor.unwrap_or(frozen.plain);
                        self.take_shot(Shot { of: Of::Piece { of, piece: area.rect }, cursor, copy })
                    }
                    Purpose::Record { sound, by_key } => {
                        let of = Recorded::Area { output, piece: area.rect };
                        self.after(wanted.delay, Then::Record(Take { of, cursor, sound, by_key }))
                    }
                };
            }
            What::Between { wanted, .. } => match stop {
                Some(Stop::Village(number)) => (Of::Workspace { number, output }, wanted),
                Some(Stop::Window(window)) => match self.world.get::<&WaylandSurface>(window) {
                    Ok(surface) => (Of::Window(surface.id.clone()), wanted),
                    Err(_) => return,
                },
                None => return,
            },
        };
        let then = match (purpose, of) {
            (Purpose::Picture { copy }, of) => Then::Take(Shot { of, cursor, copy }),
            (Purpose::Record { sound, by_key }, Of::Window(id)) => Then::Record(Take { of: Recorded::Window(id), cursor, sound, by_key }),
            (Purpose::Record { .. }, _) => return,
        };
        self.after(delay, then);
    }

    /// Something to record is being chosen, or counted down to.
    pub(super) fn about_to_record(&self) -> bool {
        let asking = &self.capture.asking;
        let records = |wanted: &Wanted| matches!(wanted.purpose, Purpose::Record { .. });
        asking.freeze.as_ref().is_some_and(|(_, wanted)| records(wanted))
            || asking.choosing.as_ref().is_some_and(|choosing| match &choosing.what {
                What::Area { wanted, .. } | What::Between { wanted, .. } => records(wanted),
                What::Share(_) => false,
            })
            || asking.counting.as_ref().is_some_and(|counting| match &counting.then {
                Then::Record(_) => true,
                Then::Freeze { wanted, .. } => records(wanted),
                Then::Take(_) => false,
            })
    }

    /// Every frame: what ends choosing, a key held in it, and the count.
    pub(crate) fn tick_choosing(&mut self) -> Next {
        self.tick_share();
        let asking = &self.capture.asking;
        let gone = asking.choosing.as_ref().is_some_and(|choosing| match (&choosing.what, self.outputs.by_name(&choosing.output)) {
            (_, None) => true,
            (What::Area { frozen, .. }, Some(slot)) => (frozen.plain.width(), frozen.plain.height()) != slot.render_size,
            (What::Between { .. }, _) => !self.switching() || self.picked().is_none(),
            (What::Share(_), _) => false,
        });
        let busy = asking.choosing.is_some() || asking.counting.is_some() || asking.freeze.is_some();
        if gone || busy && self.may_capture().is_err() {
            self.stop_choosing();
            return Next::Now;
        }
        let counts = self.count_down();
        // Taken, or drawn into the question, with a frame.
        let next = counts.or(Next::moving(self.capture.asking.freeze.is_some() || self.has_undrawn_offers()));
        let Some(repeat) = self.capture.asking.choosing.as_mut().and_then(|c| c.repeat.as_mut()) else { return next };
        if repeat.next > Instant::now() {
            return next.or(Next::At(repeat.next));
        }
        repeat.next = Instant::now() + Duration::from_secs(1) / self.config.keyboard.repeat_rate.max(1) as u32;
        let (sym, mods, again) = (repeat.sym, repeat.mods, repeat.next);
        self.press_while_choosing(sym, &mods);
        next.or(Next::At(again))
    }

    /// A key while you choose.
    pub(crate) fn choosing_key(&mut self, code: u32, sym: Keysym, mods: ModifiersState) {
        let delay = Duration::from_millis(self.config.keyboard.repeat_delay.max(1) as u64);
        let repeats = self.config.keyboard.repeat_rate > 0 && (arrow_of(sym).is_some() || is_tab(sym));
        if let Some(choosing) = &mut self.capture.asking.choosing
            && !sym.is_modifier_key()
        {
            choosing.repeat = repeats.then(|| Repeat { code, sym, mods, next: Instant::now() + delay });
        }
        self.press_while_choosing(sym, &mods);
    }

    pub(crate) fn choosing_key_up(&mut self, code: u32) {
        if let Some(choosing) = &mut self.capture.asking.choosing {
            choosing.repeat.take_if(|repeat| repeat.code == code);
        }
    }

    fn press_while_choosing(&mut self, sym: Keysym, mods: &ModifiersState) {
        let screen = self.choosing_screen();
        let Some(choosing) = &mut self.capture.asking.choosing else { return };
        match (&mut choosing.what, sym.raw()) {
            (_, keysyms::KEY_Escape) => self.stop_choosing(),
            (What::Share(share), keysyms::KEY_Return | keysyms::KEY_KP_Enter) if share.picker.chosen.is_none() => {}
            (_, keysyms::KEY_Return | keysyms::KEY_KP_Enter) => self.take_chosen(),
            (What::Share(share), _) => {
                let Some((screen, _)) = screen else { return };
                match arrow_of(sym) {
                    Some(arrow) => share.picker.arrow(way_of(arrow), screen),
                    None if is_tab(sym) => share.picker.step(!mods.shift, screen),
                    None => {}
                }
            }
            (What::Area { area, .. }, _) => {
                if let Some(arrow) = arrow_of(sym) {
                    area.arrow(arrow, mods.shift, mods.ctrl);
                }
            }
            (What::Between { .. }, _) => {
                let back = matches!(arrow_of(sym), Some(Arrow::Left | Arrow::Up)) || is_tab(sym) && mods.shift;
                if arrow_of(sym).is_some() || is_tab(sym) {
                    self.step_on(!back);
                }
            }
        }
    }

    /// Where the pointer is on the area's screen, in its pixels, and pixels per logical one.
    fn at_in_area(&self) -> Option<([f64; 2], f64)> {
        let slot = self.choosing_slot()?;
        let at = slot.local(self.pointer_location).upscale(slot.scale);
        Some(([at.x, at.y], slot.scale))
    }

    /// The screen you choose on, in the HUD's own pixels, and how many of the screen's make one.
    pub(super) fn choosing_screen(&self) -> Option<([f32; 4], f32)> {
        let slot = self.choosing_slot()?;
        let k = self.wgpu_state.hud.scale.max(0.1);
        Some(([0.0, 0.0, slot.render_size.0 as f32 / k, slot.render_size.1 as f32 / k], k))
    }

    /// What of the picker the pointer is on.
    fn pointed_offer(&self) -> Option<Hit> {
        let What::Share(share) = &self.capture.asking.choosing.as_ref()?.what else { return None };
        let ((at, _), (screen, k)) = (self.at_in_area()?, self.choosing_screen()?);
        share.picker.hit(at.map(|v| v as f32 / k), screen, &self.config.shell.font)
    }

    /// The wheel while you choose: it goes through what doesn't fit.
    pub(crate) fn choosing_wheel(&mut self, notches: f32) {
        let screen = self.choosing_screen();
        if let Some(Choosing { what: What::Share(share), .. }) = &mut self.capture.asking.choosing
            && let Some((screen, _)) = screen
        {
            share.wheel += notches;
            let lines = share.wheel.trunc();
            share.wheel -= lines;
            share.picker.scroll(-lines as i32, screen);
        }
    }

    /// True while you choose: the pointer moved, and only choosing hears of it.
    pub(crate) fn choosing_motion(&mut self) -> bool {
        if !self.choosing_a_picture() {
            return false;
        }
        self.point_nowhere();
        let (at, here) = (self.at_in_area(), self.pointer_location);
        let Some(choosing) = &mut self.capture.asking.choosing else { return true };
        let moved = std::mem::replace(&mut choosing.pointed, here) != here;
        match (&mut choosing.what, at) {
            (What::Area { area, .. }, Some((at, scale))) => area.drag(at, SLACK * scale),
            (What::Between { between, .. }, _) if moved => {
                let between = *between;
                self.pick_at(here, between);
            }
            _ => {}
        }
        true
    }

    /// True when a button is for choosing.
    pub(crate) fn choosing_button(&mut self, code: u32, state: ButtonState) -> bool {
        let (at, here, offer) = (self.at_in_area(), self.pointer_location, self.pointed_offer());
        let screen = self.choosing_screen();
        let Some(choosing) = &mut self.capture.asking.choosing else { return false };
        if state == ButtonState::Released {
            let Some(i) = choosing.buttons.iter().position(|b| *b == code) else { return false };
            choosing.buttons.swap_remove(i);
        } else {
            choosing.buttons.push(code);
        }
        if code != BTN_LEFT {
            return true;
        }
        match (&mut choosing.what, at, state) {
            (What::Area { area, .. }, Some((at, scale)), ButtonState::Pressed) => area.press(at, REACH * scale),
            (What::Area { area, .. }, _, ButtonState::Released) => {
                if area.release() {
                    self.take_chosen();
                }
            }
            // On the release, so that nothing else hears one.
            (What::Share(share), _, ButtonState::Pressed) => share.pressed = offer,
            (What::Share(share), _, ButtonState::Released) => match share.pressed.take().filter(|pressed| offer == Some(*pressed)) {
                Some(Hit::Offer(index)) => {
                    if let Some((screen, _)) = screen {
                        share.picker.choose(index, screen);
                    }
                }
                Some(Hit::Share) if share.picker.chosen.is_some() => self.take_chosen(),
                Some(Hit::No) => self.stop_choosing(),
                _ => {}
            },
            (What::Between { between, .. }, _, ButtonState::Released) => {
                let between = *between;
                if self.pick_at(here, between) {
                    self.take_chosen();
                }
            }
            _ => {}
        }
        true
    }

    pub(crate) fn choosing_cursor(&self) -> Option<CursorIcon> {
        let choosing = self.capture.asking.choosing.as_ref()?;
        let What::Area { area, .. } = &choosing.what else { return Some(CursorIcon::Default) };
        let sides = self.at_in_area().map(|(at, scale)| area.sides_at(at, REACH * scale)).unwrap_or_default();
        Some(resize_cursor(sides))
    }

    /// Over everything the shell has drawn: the area and the keys, or the count.
    pub(crate) fn draw_choosing(&mut self) {
        let mut canvas = Canvas::new(&self.config.shell.font, false);
        if let Some(choosing) = &self.capture.asking.choosing {
            let Some((screen, k)) = self.choosing_screen() else { return };
            let elsewhere = self.orb_slot().is_some_and(|orb| orb.name() != choosing.output);
            let to_record = self.about_to_record();
            let over = match &choosing.what {
                What::Area { area, .. } => {
                    let rect = area.rect.map(|v| v as f32 / k);
                    let (dim, accent) = (self.config.input.choice_dim, self.shell.params.accent_color);
                    draw_area(&mut canvas, screen, rect, (area.rect[2], area.rect[3]), dim, accent);
                    draw_keys(&mut canvas, screen, "An area", if to_record { AREA_TO_RECORD } else { AREA_KEYS }, Some(rect));
                    true
                }
                What::Share(share) => {
                    share.picker.draw(&mut canvas, screen, self.config.input.choice_dim, self.pointed_offer(), share.pressed);
                    true
                }
                What::Between { between, .. } => {
                    let what = if *between == Between::Windows { "A window" } else { "A workspace" };
                    draw_keys(&mut canvas, screen, what, if to_record { POINT_TO_RECORD } else { POINT_KEYS }, None);
                    elsewhere
                }
            };
            if over {
                self.wgpu_state.hud.swap_contents(HudContents::default());
                self.wgpu_state.orb_frame = None;
            }
        } else if let Some(counting) = self.capture.asking.counting.as_ref().filter(|counting| counting.counts) {
            let left = counting.until.saturating_duration_since(Instant::now());
            let Some(place) = self.shell.orb_place() else { return };
            draw_count(&mut canvas, place, seconds_left(left));
        } else {
            return;
        }
        self.shell.commit_canvas(&mut self.wgpu_state.hud, canvas);
    }

    /// The panel's switches as they were left.
    pub(crate) fn restore_capture(&mut self, saved: &CaptureState) {
        self.shell.set_capture(&saved.target, saved.delay_s, saved.cursor, saved.clipboard);
        let recording = &saved.recording;
        self.shell.set_recording(&recording.target, recording.delay_s, recording.cursor, &recording.sound, recording.by_processor);
        self.capture.asking.last_area = saved.area;
    }

    /// For tests: what is being chosen.
    pub(crate) fn choosing_report(&self) -> serde_json::Value {
        let asking = &self.capture.asking;
        let choosing = asking.choosing.as_ref().map(|choosing| {
            let (what, area) = match &choosing.what {
                What::Area { area, .. } => ("area", Some(area.rect)),
                What::Between { between: Between::Windows, .. } => ("window", None),
                What::Between { between: Between::Workspaces, .. } => ("workspace", None),
                What::Share(_) => ("share", None),
            };
            let (window, workspace) = self.switch_candidate();
            serde_json::json!({ "what": what, "output": choosing.output, "area": area, "window": window, "workspace": workspace })
        });
        let left = asking.counting.as_ref().filter(|c| c.counts).map(|c| seconds_left(c.until.saturating_duration_since(Instant::now())));
        serde_json::json!({ "choosing": choosing, "count": left, "share": self.share_report(), "panel": self.shell.capture_report(), "recording": self.recording_report() })
    }
}

fn way_of(arrow: Arrow) -> Way {
    match arrow {
        Arrow::Left => Way::Left,
        Arrow::Right => Way::Right,
        Arrow::Up => Way::Up,
        Arrow::Down => Way::Down,
    }
}

fn is_tab(sym: Keysym) -> bool {
    matches!(sym.raw(), keysyms::KEY_Tab | keysyms::KEY_ISO_Left_Tab)
}

fn arrow_of(sym: Keysym) -> Option<Arrow> {
    Some(match sym.raw() {
        keysyms::KEY_Left | keysyms::KEY_KP_Left => Arrow::Left,
        keysyms::KEY_Right | keysyms::KEY_KP_Right => Arrow::Right,
        keysyms::KEY_Up | keysyms::KEY_KP_Up => Arrow::Up,
        keysyms::KEY_Down | keysyms::KEY_KP_Down => Arrow::Down,
        _ => return None,
    })
}
