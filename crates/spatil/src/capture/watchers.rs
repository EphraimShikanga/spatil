//! Who sees your screen now: apps through the portal, and programs that capture it themselves.

use std::time::{Duration, Instant};

use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;

use super::orders::{Asker, Order, Source};
use super::sessions::{pid_of, program_of};
use crate::redraw::Next;
use crate::state::SpatilState;

/// A program that takes one picture is not watching. It is once it asks for a second of the same
/// thing within this long.
const SECOND_WITHIN: Duration = Duration::from_secs(60);
/// One without a session is done this long after the last picture it asked for.
const DONE_AFTER: Duration = Duration::from_secs(2);
/// The light is on for this long at least, so that nobody watches unnoticed for a moment.
const LIT_AT_LEAST: Duration = Duration::from_secs(2);

/// One client that captures one thing.
#[derive(Debug, Clone)]
struct Seen {
    id: u64,
    client: ClientId,
    source: Source,
    /// Through the portal: its session. It stands for an app it doesn't name.
    portal: Option<ExtImageCopyCaptureSessionV1>,
    pid: Option<u32>,
    name: String,
    /// The PipeWire stream it goes out on, by serial.
    cast: Option<u32>,
    asked: Instant,
    /// Since when it is watching.
    lit: Option<Instant>,
}

/// Someone who sees your screen, as a line says it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Watching {
    pub app: String,
    pub pid: Option<u32>,
    /// A whole screen, and not one window.
    pub whole: bool,
    /// What Stop ends.
    pub ids: Vec<u64>,
}

#[derive(Default)]
pub struct Watchers {
    seen: Vec<Seen>,
    last_id: u64,
    /// You pressed Stop on these programs: they get no more pictures.
    refused: Vec<ClientId>,
    /// The PipeWire streams that already belong to someone.
    taken: Vec<u32>,
}

/// Whether a second request makes it watching, or starts the count again.
fn watches(since_last: Duration) -> bool {
    since_last < SECOND_WITHIN
}

/// When `over` may turn true by itself.
fn over_at(alive: bool, asked: Instant, lit: Option<Instant>, portal: bool) -> Option<Instant> {
    match lit {
        Some(_) if alive => None,
        Some(lit) if portal => Some(lit + LIT_AT_LEAST),
        Some(lit) => Some((lit + LIT_AT_LEAST).max(asked + DONE_AFTER)),
        None => Some(asked + SECOND_WITHIN),
    }
}

/// It has stopped, and the light has been on long enough.
fn over(alive: bool, since_asked: Duration, lit: Option<Duration>, portal: bool) -> bool {
    match lit {
        Some(lit) => !alive && lit >= LIT_AT_LEAST && (portal || since_asked >= DONE_AFTER),
        None => since_asked >= SECOND_WITHIN,
    }
}

/// `wf-recorder` is said as "Wf-recorder".
fn as_a_name(program: &str) -> String {
    let mut chars = program.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_else(|| "A program".into())
}

impl Watchers {
    fn add(&mut self, client: ClientId, source: Source, portal: Option<ExtImageCopyCaptureSessionV1>, pid: Option<i32>) -> &mut Seen {
        self.last_id += 1;
        let name = match portal {
            Some(_) => "An app".to_string(),
            None => as_a_name(&pid.and_then(program_of).unwrap_or_default()),
        };
        let (now, pid) = (Instant::now(), pid.and_then(|pid| u32::try_from(pid).ok()));
        self.seen.push(Seen { id: self.last_id, client, source, lit: portal.is_some().then_some(now), portal, pid, name, cast: None, asked: now });
        self.seen.last_mut().expect("just added")
    }

    pub(super) fn refuses(&self, object: &impl Resource) -> bool {
        object.client().is_some_and(|client| self.refused.contains(&client.id()))
    }
}

impl SpatilState {
    /// The portal shows an app something from now on.
    pub(super) fn portal_shows(&mut self, object: &ExtImageCopyCaptureSessionV1) {
        let source = self.capture.orders.session(object).map(|session| session.source.clone());
        let (Some(client), Some(source)) = (object.client(), source) else { return };
        self.capture.watchers.add(client.id(), source, Some(object.clone()), pid_of(object));
        self.name_watchers();
        self.hold_a_banner();
    }

    /// Someone asks for a picture. False: you stopped them.
    pub(super) fn note_asked(&mut self, order: &Order) -> bool {
        let (client, pid) = match &order.asker {
            Asker::Session(asker) => (asker.session.client(), pid_of(&asker.session)),
            Asker::Screencopy { frame, .. } => (frame.client(), pid_of(frame)),
            Asker::Own(_) => return true,
        };
        let Some(client) = client.map(|client| client.id()) else { return true };
        if self.capture.watchers.refused.contains(&client) {
            return false;
        }
        if pid.and_then(|pid| u32::try_from(pid).ok()).is_some_and(|pid| self.is_recorder(pid)) {
            return true;
        }
        let portal = matches!(&order.asker, Asker::Session(a) if self.capture.orders.session(&a.session).is_some_and(|s| s.portal));
        if portal || order.of_cursor {
            return true;
        }
        let watchers = &mut self.capture.watchers;
        match watchers.seen.iter_mut().find(|seen| seen.portal.is_none() && seen.client == client && seen.source == order.source) {
            None => _ = watchers.add(client, order.source.clone(), None, pid),
            Some(seen) => {
                let last = std::mem::replace(&mut seen.asked, Instant::now());
                if seen.lit.is_none() && watches(last.elapsed()) {
                    seen.lit = Some(Instant::now());
                    self.name_watchers();
                    self.hold_a_banner();
                }
            }
        }
        true
    }

    fn still_capturing(&self, seen: &Seen) -> bool {
        let orders = &self.capture.orders;
        if let Some(portal) = &seen.portal {
            return orders.session(portal).is_some();
        }
        let theirs = |object: Option<ClientId>, source: &Source| object.as_ref() == Some(&seen.client) && *source == seen.source;
        orders.sessions.iter().any(|s| !s.of_cursor && theirs(s.object.client().map(|c| c.id()), &s.source))
            || orders.waiting.iter().any(|order| match &order.asker {
                Asker::Screencopy { frame, .. } => theirs(frame.client().map(|c| c.id()), &order.source),
                _ => false,
            })
    }

    /// Every frame: drops who has stopped.
    pub(crate) fn tick_watchers(&mut self) -> Next {
        let gone: Vec<u64> = self.capture.watchers.seen.iter()
            .filter(|seen| over(self.still_capturing(seen), seen.asked.elapsed(), seen.lit.map(|at| at.elapsed()), seen.portal.is_some()))
            .map(|seen| seen.id)
            .collect();
        if !gone.is_empty() {
            self.capture.watchers.seen.retain(|seen| !gone.contains(&seen.id));
            self.sync_privacy();
        }
        let seen = self.capture.watchers.seen.iter();
        Next::at(seen.filter_map(|seen| over_at(self.still_capturing(seen), seen.asked, seen.lit, seen.portal.is_some())).min())
    }

    /// PipeWire says who takes a picture the portal hands out. Its streams and our sessions begin in
    /// the same order, one for one.
    pub(crate) fn name_watchers(&mut self) {
        let casts = self.sound.as_ref().map(|sound| sound.casts.clone()).unwrap_or_default();
        let watchers = &mut self.capture.watchers;
        watchers.taken.retain(|serial| casts.iter().any(|cast| cast.serial == *serial));
        for cast in &casts {
            if watchers.taken.contains(&cast.serial) {
                continue;
            }
            let theirs = |seen: &&mut Seen| seen.portal.is_some() && seen.cast.is_none() && seen.pid == cast.pid;
            if let Some(seen) = watchers.seen.iter_mut().find(theirs) {
                seen.cast = Some(cast.serial);
                watchers.taken.push(cast.serial);
            }
        }
        let mut names = Vec::new();
        for seen in &watchers.seen {
            let viewer = match seen.cast {
                Some(serial) => casts.iter().find(|cast| cast.serial == serial).and_then(|cast| cast.viewers.first().cloned()),
                None if seen.portal.is_none() => Some((seen.name.clone(), seen.pid)),
                None => None,
            };
            if let Some((name, pid)) = viewer {
                names.push((seen.id, name, pid));
            }
        }
        for (id, name, pid) in names {
            let name = pid.and_then(|pid| self.app_with(pid)).unwrap_or(name);
            if let Some(seen) = self.capture.watchers.seen.iter_mut().find(|seen| seen.id == id) {
                seen.name = name;
                if seen.portal.is_none() {
                    seen.pid = pid;
                }
            }
        }
        self.sync_privacy();
    }

    /// The process to look for a window of: the app's, not the portal's.
    fn viewer_pid(&self, seen: &Seen) -> Option<u32> {
        let Some(serial) = seen.cast else { return seen.pid.filter(|_| seen.portal.is_none()) };
        let casts = &self.sound.as_ref()?.casts;
        casts.iter().find(|cast| cast.serial == serial)?.viewers.first()?.1
    }

    /// Who sees your screen now; an app that sees two of your screens is one line.
    pub(crate) fn watching(&self) -> Vec<Watching> {
        let mut out: Vec<Watching> = Vec::new();
        for seen in self.capture.watchers.seen.iter().filter(|seen| seen.lit.is_some()) {
            let whole = matches!(seen.source, Source::Output(_));
            match out.iter_mut().find(|line| line.app == seen.name && line.whole == whole) {
                Some(line) => line.ids.push(seen.id),
                None => out.push(Watching { app: seen.name.clone(), pid: self.viewer_pid(seen), whole, ids: vec![seen.id] }),
            }
        }
        out
    }

    /// Messages wait: with Focus, or while somebody sees a whole screen or you record one.
    pub(crate) fn holds_messages(&self) -> bool {
        self.shell.agent.focus || self.config.capture.hold_messages && (self.shows_a_screen() || self.records_a_screen())
    }

    fn shows_a_screen(&self) -> bool {
        self.capture.watchers.seen.iter().any(|seen| seen.lit.is_some() && matches!(seen.source, Source::Output(_)))
    }

    /// Stop on a line. An app hears it from the portal; a program that captures by itself gets
    /// nothing more until it connects again.
    pub(crate) fn stop_watching(&mut self, ids: &[u64]) {
        let (stopped, others): (Vec<Seen>, Vec<Seen>) = std::mem::take(&mut self.capture.watchers.seen).into_iter().partition(|seen| ids.contains(&seen.id));
        self.capture.watchers.seen = others;
        for Seen { client, source, portal, .. } in stopped {
            if let Some(session) = portal {
                self.stop_session(&session);
                continue;
            }
            let of_client = |object: Option<smithay::reexports::wayland_server::Client>| object.is_some_and(|c| c.id() == client);
            let sessions: Vec<_> = self.capture.orders.sessions.iter().map(|s| s.object.clone()).filter(|s| of_client(s.client())).collect();
            for session in &sessions {
                self.stop_session(session);
            }
            let waiting = self.capture.orders.take(|order| match &order.asker {
                Asker::Screencopy { frame, .. } => of_client(frame.client()),
                _ => false,
            });
            for order in waiting {
                self.picture_failed(order, false);
            }
            tracing::info!("capture: {source:?} is no longer given to a program you stopped");
            self.capture.watchers.refused.push(client);
        }
        self.sync_privacy();
    }

    /// The key, the drawer and the command: nobody sees your screen any more.
    pub(crate) fn stop_sharing(&mut self) {
        let all: Vec<u64> = self.watching().into_iter().flat_map(|line| line.ids).collect();
        if all.is_empty() {
            return self.shell.show_hint("Nothing is shared");
        }
        self.stop_watching(&all);
    }

    /// The processes that hand a picture of a screen to somebody now, whoever's session they are of.
    pub(crate) fn portal_viewed(&self) -> Vec<u32> {
        let casts = self.sound.as_ref().map(|sound| &sound.casts[..]).unwrap_or_default();
        casts.iter().filter_map(|cast| cast.pid).collect()
    }
}

#[cfg(test)]
#[path = "../tests/capture/watchers.rs"]
mod tests;
