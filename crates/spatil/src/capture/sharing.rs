//! "An app wants to see your screen": who asks, what it may be shown, and what you answered.

use std::time::{Duration, Instant};

use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1;
use smithay::reexports::wayland_server::Resource;
use spatil_shell::picker::{Offer, PICTURE, Picker};
use spatil_ipc::SpatilEvent;

use super::choosing::{Choosing, What};
use super::orders::Source;
use crate::scene::components::WaylandSurface;
use crate::state::SpatilState;

/// The app begins this soon after your yes; later, it asks again.
const GRANT_LASTS: Duration = Duration::from_secs(60);
/// Pictures of windows drawn with one frame, so that many windows don't hold it up.
const PICTURES_A_FRAME: usize = 4;

/// What the keys of the picker's pictures begin with.
pub(crate) const KEY: &str = "share:";

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum By {
    /// A command waiting on the IPC socket for one of these lines; none: it takes any.
    Program { client: u64, lines: Vec<String> },
    /// A capture that began without a yes. It gets no picture until there is one.
    Held(ExtImageCopyCaptureSessionV1),
}

/// One thing it may be shown.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    source: Source,
    /// The answer that names it.
    line: String,
    /// Its picture's key.
    key: String,
    drawn: bool,
}

/// The picker while it is open.
pub struct Share {
    by: By,
    shown: Vec<Shown>,
    pub(super) picker: Picker,
    pub(super) pressed: Option<spatil_shell::picker::Hit>,
    /// What is left of a notch.
    pub(super) wheel: f32,
}

#[derive(Default)]
pub struct Sharing {
    /// Asked while a window was being dragged or something else was being chosen.
    waiting: Option<By>,
    /// What you said yes to, until the app begins.
    grants: Vec<(Source, Instant)>,
}

/// The line that answers for a window or a screen: one of `lines`, or, with none, its own.
/// The backend writes `Window: TITLE (IDENTIFIER)` and `Monitor: NAME DESCRIPTION`.
fn line_for(lines: &[String], screen: bool, name: &str) -> Option<String> {
    let kind = if screen { "Monitor" } else { "Window" };
    if lines.is_empty() {
        return Some(format!("{kind}: {name}"));
    }
    let names = |line: &str| {
        let Some(rest) = line.strip_prefix(kind).and_then(|rest| rest.strip_prefix(": ")) else { return false };
        match screen {
            true => rest.split(' ').next() == Some(name),
            false => rest == name || rest.strip_suffix(')').and_then(|rest| rest.rsplit_once('(')).is_some_and(|(_, id)| id == name),
        }
    };
    lines.iter().find(|line| names(line)).cloned()
}

/// The last of the halved sizes that is still at least `room` one way.
fn halvings(size: (u32, u32), room: (u32, u32)) -> u32 {
    let (w, h) = (size.0 / room.0.max(1), size.1 / room.1.max(1));
    w.max(h).max(1).ilog2()
}

impl SpatilState {
    /// A program asks what an app may see. It is answered once, on its own connection.
    pub(crate) fn ask_to_share(&mut self, client: u64, lines: Vec<String>) {
        self.ask(By::Program { client, lines });
    }

    /// One question at a time; while locked, the answer is no.
    fn ask(&mut self, by: By) {
        self.wake("an app wants to see the screen");
        if self.may_capture().is_err() || self.sharing_asked() {
            return self.answer(by, None);
        }
        self.capture.sharing.waiting = Some(by);
    }

    fn sharing_asked(&self) -> bool {
        self.capture.sharing.waiting.is_some() || self.open_share().is_some()
    }

    fn open_share(&self) -> Option<&Share> {
        match &self.capture.asking.choosing.as_ref()?.what {
            What::Share(share) => Some(share),
            _ => None,
        }
    }

    fn answer(&mut self, by: By, yes: Option<Shown>) {
        match (by, yes) {
            (By::Program { client, .. }, yes) => {
                let line = yes.as_ref().map(|shown| shown.line.clone());
                if let Some(shown) = yes {
                    self.capture.sharing.grants.push((shown.source, Instant::now()));
                }
                self.tell_ipc_client(client, &SpatilEvent::with_data("share_picked", serde_json::json!({ "line": line })));
            }
            (By::Held(session), Some(_)) => {
                self.capture.orders.let_go(&session);
                self.wake("a share begins");
                self.portal_shows(&session);
            }
            (By::Held(session), None) => self.stop_session(&session),
        }
    }

    pub(super) fn answer_share(&mut self, share: Share, yes: bool) {
        for shown in &share.shown {
            self.wgpu_state.hud.remove_tray_icon(&shown.key);
        }
        let chosen = share.picker.chosen.filter(|_| yes).and_then(|i| share.shown.into_iter().nth(i));
        self.answer(share.by, chosen);
    }

    /// Who asked no longer waits for the answer.
    pub(crate) fn asker_gone(&mut self, client: u64) {
        let theirs = |by: &By| matches!(by, By::Program { client: asked, .. } if *asked == client);
        self.capture.sharing.waiting.take_if(|by| theirs(by));
        if self.open_share().is_some_and(|share| theirs(&share.by)) {
            self.stop_choosing();
        }
    }

    /// True, once: you said yes to this.
    pub(super) fn take_grant(&mut self, source: &Source) -> bool {
        let grants = &mut self.capture.sharing.grants;
        grants.retain(|(_, at)| at.elapsed() < GRANT_LASTS);
        grants.iter().position(|(of, _)| of == source).map(|i| grants.swap_remove(i)).is_some()
    }

    /// A capture began that nobody said yes to: it waits, and you are asked.
    pub(super) fn ask_about(&mut self, session: ExtImageCopyCaptureSessionV1) {
        self.ask(By::Held(session));
    }

    /// Every frame: opens the picker once your hands are free, and drops what is gone from it.
    pub(super) fn tick_share(&mut self) {
        if self.may_capture().is_err()
            && let Some(by) = self.capture.sharing.waiting.take()
        {
            self.answer(by, None);
        }
        if self.capture.sharing.waiting.is_some()
            && !self.handling_a_window()
            && !self.shell.password.out()
            && let Some(by) = self.capture.sharing.waiting.take()
        {
            self.open_picker(by);
        }
        self.refresh_picker();
    }

    fn open_picker(&mut self, by: By) {
        let Some(output) = self.outputs.at(self.pointer_location).or(self.outputs.primary()).map(|slot| slot.name().to_string()) else {
            return self.answer(by, None);
        };
        let (shown, offers) = self.offers_for(&by, &output).into_iter().unzip::<_, _, Vec<_>, Vec<_>>();
        if offers.is_empty() {
            return self.answer(by, None);
        }
        let again = matches!(by, By::Held(_));
        let picker = Picker::new(offers, again, self.config.capture.hold_messages);
        let share = Share { by, shown, picker, pressed: None, wheel: 0.0 };
        self.begin_choosing(output, What::Share(Box::new(share)));
    }

    /// The windows, last used first, then the screens, yours first.
    fn offers_for(&mut self, by: &By, here: &str) -> Vec<(Shown, Offer)> {
        let (lines, only) = match by {
            By::Program { lines, .. } => (lines.clone(), None),
            By::Held(session) => match self.capture.orders.session(session) {
                Some(session) => (Vec::new(), Some(session.source.clone())),
                None => return Vec::new(),
            },
        };
        let wanted = |source: &Source| only.as_ref().is_none_or(|only| only == source);
        let mut out = Vec::new();
        for window in self.window_order() {
            let Some((id, number)) = self.world.get::<&WaylandSurface>(window).ok().map(|w| (w.id.clone(), w.window_id)) else { continue };
            let Some(identifier) = self.foreign_toplevels.get(&id).map(|handle| handle.identifier()) else { continue };
            let source = Source::Window(id.clone());
            let Some(line) = line_for(&lines, false, &identifier).filter(|_| wanted(&source)) else { continue };
            let Some(toplevel) = self.toplevels.iter().find(|t| t.wl_surface().id() == id) else { continue };
            let (title, app_id) = crate::handlers::foreign_toplevel_list::title_and_app_id(toplevel.wl_surface());
            let about = if app_id.is_empty() { String::new() } else { self.app_name(&app_id) };
            let title = Some(spatil_services::sanitize::sanitize_to(&title, 200)).filter(|title| !title.is_empty());
            let name = title.unwrap_or_else(|| if about.is_empty() { "A window".into() } else { about.clone() });
            let shown = Shown { source, line, key: format!("{KEY}window-{number}"), drawn: false };
            out.push((shown, Offer { name, about, picture: None, screen: false }));
        }
        let mut screens: Vec<(String, (u32, u32))> = self.outputs.iter().map(|slot| (slot.name().to_string(), slot.render_size)).collect();
        screens.sort_by_key(|(name, _)| name != here);
        for (name, (w, h)) in screens {
            let source = Source::Output(name.clone());
            let Some(line) = line_for(&lines, true, &name).filter(|_| wanted(&source)) else { continue };
            let about = format!("{}{w} × {h}", if name == here { "This screen · " } else { "" });
            let shown = Shown { source, line, key: format!("{KEY}screen-{name}"), drawn: false };
            out.push((shown, Offer { name, about, picture: None, screen: true }));
        }
        out
    }

    fn still_offered(&self, source: &Source) -> bool {
        match source {
            Source::Window(id) => self.foreign_toplevels.contains_key(id),
            Source::Output(name) => self.outputs.by_name(name).is_some(),
        }
    }

    fn refresh_picker(&mut self) {
        let Some(share) = self.open_share() else { return };
        let ended = matches!(&share.by, By::Held(session) if self.capture.orders.session(session).is_none());
        let kept: Vec<bool> = share.shown.iter().map(|shown| self.still_offered(&shown.source)).collect();
        if ended || kept.iter().all(|kept| !kept) {
            return self.stop_choosing();
        }
        if self.choosing_slot().is_none()
            && let Some(other) = self.outputs.primary().map(|slot| slot.name().to_string())
            && let Some(choosing) = &mut self.capture.asking.choosing
        {
            choosing.output = other;
            self.sync_hud();
        }
        let Some((screen, _)) = self.choosing_screen().filter(|_| kept.contains(&false)) else { return };
        let Some(Choosing { what: What::Share(share), .. }) = &mut self.capture.asking.choosing else { return };
        let chosen = share.picker.chosen.filter(|i| kept[*i]).map(|i| kept[..i].iter().filter(|kept| **kept).count());
        let mut is_kept = kept.iter();
        let gone: Vec<Shown> = share.shown.extract_if(.., |_| !is_kept.next().is_some_and(|kept| *kept)).collect();
        let offers = share.picker.offers.iter().zip(&kept).filter(|(_, kept)| **kept).map(|(offer, _)| offer.clone()).collect();
        share.picker.put_offers(offers, chosen, screen);
        for shown in gone {
            self.wgpu_state.hud.remove_tray_icon(&shown.key);
        }
    }

    /// With a frame: a few of the pictures the picker still lacks. True: it drew some.
    pub(super) fn has_undrawn_offers(&self) -> bool {
        self.open_share().is_some_and(|share| share.shown.iter().any(|shown| !shown.drawn))
    }

    pub(super) fn draw_offers(&mut self) -> bool {
        let Some(share) = self.open_share().filter(|_| self.may_capture().is_ok()) else { return false };
        let undrawn = share.shown.iter().enumerate().filter(|(_, shown)| !shown.drawn);
        let next: Vec<(usize, Shown)> = undrawn.take(PICTURES_A_FRAME).map(|(i, shown)| (i, shown.clone())).collect();
        let k = self.wgpu_state.hud.scale.max(0.1);
        let room = PICTURE.map(|side| (side * k).ceil() as u32);
        for (index, shown) in &next {
            let picture = self.picture_of(&shown.source, (room[0], room[1]));
            let size = picture.as_ref().map(|picture| (picture.width(), picture.height()));
            if let Some(picture) = picture {
                self.wgpu_state.hud.place_picture(shown.key.clone(), picture);
            }
            let Some(Choosing { what: What::Share(share), .. }) = &mut self.capture.asking.choosing else { break };
            share.shown[*index].drawn = true;
            share.picker.offers[*index].picture = size.map(|size| (shown.key.clone(), size));
        }
        !next.is_empty()
    }

    /// `source` as it looks now, halved until it is about as large as `room`.
    fn picture_of(&mut self, source: &Source, room: (u32, u32)) -> Option<wgpu::Texture> {
        let whole = |texture: &wgpu::Texture| texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut picture = match source {
            Source::Window(id) => {
                let flat = self.window_picture(id, false)?;
                let texture = self.capture.orders.blank(&self.wgpu_state, flat.size);
                self.wgpu_state.draw_flat(&flat.parts, None, &whole(&texture), flat.size);
                texture
            }
            Source::Output(name) => {
                let index = self.outputs.index_of(name)?;
                let size = self.outputs.get(index)?.render_size;
                let texture = self.capture.orders.blank(&self.wgpu_state, size);
                self.draw_bare(index, &whole(&texture), false);
                texture
            }
        };
        for _ in 0..halvings((picture.width(), picture.height()), room) {
            let half = ((picture.width() / 2).max(1), (picture.height() / 2).max(1));
            let smaller = self.capture.orders.blank(&self.wgpu_state, half);
            let gpu = &self.wgpu_state;
            gpu.rotate_pipeline.shrink(&gpu.device, &gpu.queue, &whole(&picture), &whole(&smaller));
            self.capture.orders.spare(std::mem::replace(&mut picture, smaller));
        }
        Some(picture)
    }

    /// For tests: the picker, and where its parts are.
    pub(super) fn share_report(&self) -> serde_json::Value {
        let (Some(share), Some((screen, _))) = (self.open_share(), self.choosing_screen()) else { return serde_json::Value::Null };
        let layout = share.picker.layout(screen, &self.config.shell.font);
        let offers: Vec<_> = share.picker.offers.iter().zip(&share.shown).enumerate().map(|(i, (offer, shown))| {
            let rect = layout.tiles.iter().find(|(tile, _)| *tile == i).map(|(_, rect)| rect);
            serde_json::json!({
                "name": offer.name, "about": offer.about, "screen": offer.screen, "line": shown.line,
                "picture": offer.picture.as_ref().map(|(_, size)| size), "rect": rect,
            })
        }).collect();
        serde_json::json!({
            "offers": offers, "chosen": share.picker.chosen, "again": share.picker.again, "says": share.picker.says(),
            "card": layout.card, "yes": layout.share, "no": layout.no,
        })
    }
}

#[cfg(test)]
#[path = "../tests/capture/sharing.rs"]
mod tests;
