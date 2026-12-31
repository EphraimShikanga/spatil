//! What an app captures over time: a screen, a window or the cursor, and what it was last told.

use std::time::{Duration, Instant};

use smithay::output::Output;
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::{
    ext_image_copy_capture_cursor_session_v1::ExtImageCopyCaptureCursorSessionV1,
    ext_image_copy_capture_frame_v1::{ExtImageCopyCaptureFrameV1, FailureReason},
    ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1,
};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::{wl_output, wl_surface::WlSurface};
use smithay::utils::{Logical, Point};

use super::orders::{Asker, Order, Source};
use super::window::WindowPicture;
use crate::renderer::picture::{FlatCursor, FlatPart};
use crate::state::SpatilState;

/// The cursor picture's size while there is no cursor to measure.
const NO_CURSOR: (u32, u32) = (24, 24);

/// The portal gets a window that stands still again this often: its stream drops what it held
/// whenever it pauses.
const STILL_AGAIN: Duration = Duration::from_millis(500);
/// And any app a screen that rests: few expect to wait for ever.
pub(super) const SCREEN_AGAIN: Duration = Duration::from_millis(300);

/// How long the portal's backend has to ask for one more frame before it is told of the end anyway.
const TOLD_WITHIN: Duration = Duration::from_secs(1);

/// One frame of a session, and the session it is for.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionFrame {
    pub frame: ExtImageCopyCaptureFrameV1,
    pub session: ExtImageCopyCaptureSessionV1,
}

pub struct Session {
    pub object: ExtImageCopyCaptureSessionV1,
    pub source: Source,
    /// It captures the cursor over `source`, not `source`.
    pub of_cursor: bool,
    pub cursor: bool,
    /// As last told.
    pub size: (u32, u32),
    /// It looks different from its last picture.
    pub dirty: bool,
    /// Its last picture was black, because the session is locked or the screen is off.
    pub black: bool,
    filled_at: Option<Instant>,
    /// Where the window's parts, or which cursor, its last picture showed.
    drawn: Option<Drawn>,
    /// The portal's backend asked for it, for an app.
    pub portal: bool,
    /// It gets no picture before you said yes to it.
    pub held: bool,
    pub frame: Option<ExtImageCopyCaptureFrameV1>,
}

#[derive(Debug, Clone, PartialEq)]
enum Drawn {
    Window(Vec<FlatPart>, Option<FlatCursor>),
    Cursor(String),
}

pub struct CursorSession {
    pub object: ExtImageCopyCaptureCursorSessionV1,
    pub source: Source,
    pub given: bool,
    /// Its tip on the source and its hotspot, as last told; None: elsewhere.
    told: Option<((i32, i32), (i32, i32))>,
}

impl Session {
    /// When what stays the same is shown again to an app that keeps asking; None: never.
    pub(super) fn asked_again_at(&self) -> Option<Instant> {
        let after = match self.source {
            _ if self.of_cursor => return None,
            Source::Output(_) => SCREEN_AGAIN,
            Source::Window(_) if self.portal => STILL_AGAIN,
            Source::Window(_) => return None,
        };
        Some(self.filled_at.map_or_else(Instant::now, |at| at + after))
    }
}

impl CursorSession {
    pub fn new(object: ExtImageCopyCaptureCursorSessionV1, source: Source) -> Self {
        Self { object, source, given: false, told: None }
    }
}

/// The process whose object this is.
pub(super) fn pid_of(object: &impl Resource) -> Option<i32> {
    let handle = smithay::reexports::wayland_server::DisplayHandle::from(object.handle().upgrade()?);
    object.client()?.get_credentials(&handle).ok().map(|who| who.pid)
}

/// The system's own way of sharing asks for it, for an app.
fn by_portal(object: &ExtImageCopyCaptureSessionV1) -> bool {
    pid_of(object).and_then(program_of).is_some_and(|program| program == PORTAL)
}

/// The backend of the portal, by its program's name.
pub(crate) const PORTAL: &str = "xdg-desktop-portal-wlr";

/// The name of the program that runs as `pid`.
pub(crate) fn program_of(pid: i32) -> Option<String> {
    let path = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    // Updated while it runs.
    Some(name.strip_suffix(" (deleted)").map_or(name.clone(), str::to_string))
}

impl SpatilState {
    /// What `output` is to a capture; None once it is gone.
    pub fn capture_source_of(&self, output: &wl_output::WlOutput) -> Option<Source> {
        let name = Output::from_resource(output)?.name();
        self.outputs.by_name(&name).map(|_| Source::Output(name))
    }

    /// The size of the source's picture now; None: it is gone.
    fn picture_size(&self, source: &Source, of_cursor: bool) -> Option<(u32, u32)> {
        let size = match source {
            Source::Output(name) => self.outputs.by_name(name).map(|s| s.render_size),
            Source::Window(id) => self.window_picture(id, false).map(|p| p.size),
        }?;
        match of_cursor {
            true => Some(self.cursor.shown.as_ref().map_or(NO_CURSOR, |image| image.size)),
            false => Some(size),
        }
    }

    pub fn begin_capture_session(&mut self, object: ExtImageCopyCaptureSessionV1, source: Option<Source>, of_cursor: bool, cursor: bool) {
        let size = source.as_ref().and_then(|s| self.picture_size(s, of_cursor));
        let (Some(source), Some(size)) = (source, size) else {
            return object.stopped();
        };
        crate::handlers::image_copy_capture::tell_constraints(&object, size, &self.wgpu_state);
        if self.capture.watchers.refuses(&object) {
            return object.stopped();
        }
        let portal = !of_cursor && by_portal(&object);
        let held = portal && !self.take_grant(&source) && !self.config.capture.share_again;
        let session = object.clone();
        self.capture.orders.sessions.push(Session {
            object,
            source,
            of_cursor,
            cursor,
            size,
            dirty: true,
            black: false,
            filled_at: None,
            drawn: None,
            portal,
            held,
            frame: None,
        });
        self.watch_the_dark();
        match (held, of_cursor) {
            (true, _) => self.ask_about(session),
            (false, false) if portal => self.portal_shows(&session),
            _ => {}
        }
    }

    pub(super) fn session_of(&self, asker: &Asker) -> Option<&Session> {
        let Asker::Session(asker) = asker else { return None };
        self.capture.orders.sessions.iter().find(|s| s.object == asker.session)
    }

    /// The picture a window's or a cursor's session waits for, when it has something new.
    pub(super) fn due_picture(&self, order: &Order) -> Option<WindowPicture> {
        let session = self.session_of(&order.asker)?;
        let still = session.asked_again_at().is_some_and(|at| at <= Instant::now());
        if !session.dirty && !still {
            return None;
        }
        match (&session.source, session.of_cursor) {
            (_, true) => self.cursor_picture(),
            (Source::Window(id), false) => self.window_picture(id, session.cursor),
            _ => None,
        }
    }

    fn cursor_picture(&self) -> Option<WindowPicture> {
        let image = self.cursor.shown.as_ref()?;
        let size = image.size;
        let rect = [0.0, 0.0, size.0 as f32, size.1 as f32];
        Some(WindowPicture { parts: Vec::new(), cursor: Some(FlatCursor { source: image.source.clone(), rect }), size })
    }

    pub(super) fn session_filled(&mut self, asker: &Asker, black: bool) {
        let Asker::Session(asker) = asker else { return };
        if let Some(session) = self.capture.orders.sessions.iter_mut().find(|s| s.object == asker.session) {
            // After black, the real thing is new.
            session.dirty = black;
            session.black = black;
            session.filled_at = Some(Instant::now());
        }
    }

    /// Before pictures are handed out: sizes that changed, sources that are gone, windows and
    /// cursors that moved.
    pub(super) fn refresh_sessions(&mut self) {
        let mut sessions = std::mem::take(&mut self.capture.orders.sessions);
        sessions.retain_mut(|session| {
            let Some(size) = self.picture_size(&session.source, session.of_cursor) else {
                self.end(&session.object, session.portal);
                return false;
            };
            if size != session.size {
                session.size = size;
                session.dirty = true;
                crate::handlers::image_copy_capture::tell_constraints(&session.object, size, &self.wgpu_state);
            }
            let drawn = match (&session.source, session.of_cursor) {
                (_, true) => self.cursor.shown.as_ref().map(|image| Drawn::Cursor(image.key.clone())),
                (Source::Window(id), false) => {
                    self.window_picture(id, session.cursor).map(|p| Drawn::Window(p.parts, p.cursor))
                }
                _ => None,
            };
            if drawn != session.drawn {
                session.drawn = drawn;
                session.dirty = true;
            }
            true
        });
        sessions.append(&mut self.capture.orders.sessions);
        self.capture.orders.sessions = sessions;
        self.end_the_silent();
        self.refresh_cursor_sessions();
    }

    /// Ends one from here. Its app is told.
    pub(super) fn stop_session(&mut self, object: &ExtImageCopyCaptureSessionV1) {
        let sessions = &mut self.capture.orders.sessions;
        if let Some(at) = sessions.iter().position(|s| s.object == *object) {
            let portal = sessions.remove(at).portal;
            self.end(object, portal);
        }
    }

    /// Tells an app that its session is over. xdg-desktop-portal-wlr 0.8.4 can crash on `stopped`
    /// unless it waits for a frame just then, and take every other share with it.
    fn end(&mut self, object: &ExtImageCopyCaptureSessionV1, portal: bool) {
        if portal && !self.capture.orders.awaits(object) {
            self.wake_at(Instant::now() + TOLD_WITHIN, "a share ends");
            return self.capture.orders.ending.push((object.clone(), Instant::now()));
        }
        object.stopped();
        self.stop_orders(object);
    }

    fn end_the_silent(&mut self) {
        for (object, _) in self.capture.orders.ending.extract_if(.., |(_, since)| since.elapsed() >= TOLD_WITHIN) {
            object.stopped();
        }
    }

    pub(super) fn stop_orders(&mut self, session: &ExtImageCopyCaptureSessionV1) {
        let of_session = |asker: &Asker| matches!(asker, Asker::Session(a) if a.session == *session);
        for order in self.capture.orders.drain(of_session) {
            if let Asker::Session(asker) = &order.asker {
                asker.frame.failed(FailureReason::Stopped);
            }
        }
    }

    fn refresh_cursor_sessions(&mut self) {
        let mut cursors = std::mem::take(&mut self.capture.orders.cursors);
        for cursor in &mut cursors {
            let now = self.cursor_over(&cursor.source);
            match (&cursor.told, &now) {
                (None, Some(_)) => cursor.object.enter(),
                (Some(_), None) => cursor.object.leave(),
                _ => {}
            }
            if let Some((tip, hotspot)) = now {
                if cursor.told.is_none_or(|(_, told)| told != hotspot) {
                    cursor.object.hotspot(hotspot.0, hotspot.1);
                }
                if cursor.told.is_none_or(|(told, _)| told != tip) {
                    cursor.object.position(tip.0, tip.1);
                }
            }
            cursor.told = now;
        }
        cursors.append(&mut self.capture.orders.cursors);
        self.capture.orders.cursors = cursors;
    }

    /// The cursor's tip on `source` and its hotspot, both in pixels.
    fn cursor_over(&self, source: &Source) -> Option<((i32, i32), (i32, i32))> {
        let image = self.cursor.shown.as_ref().filter(|_| !self.session_locked())?;
        let tip: Point<f64, Logical> = match source {
            Source::Output(name) => {
                let index = self.outputs.index_at(self.pointer_location)?;
                let slot = self.outputs.get(index).filter(|s| s.name() == name)?;
                slot.local(self.pointer_location).upscale(slot.scale)
            }
            Source::Window(id) => {
                let picture = self.window_picture(id, true)?;
                let [x, y, w, h] = picture.cursor?.rect;
                let (pixels, hotspot) = (image.size, image.hotspot);
                let at = |start: f32, side: f32, of: u32, spot: i32| f64::from(start + side * spot as f32 / of.max(1) as f32);
                (at(x, w, pixels.0, hotspot.0), at(y, h, pixels.1, hotspot.1)).into()
            }
        };
        Some(((tip.x.round() as i32, tip.y.round() as i32), image.hotspot))
    }

    /// The window is being captured, so it must keep drawing wherever it stands.
    pub(crate) fn captures_surface(&self, root: &WlSurface) -> bool {
        self.capture.orders.captures(&root.id())
    }

    /// The window is gone.
    pub(crate) fn stop_capturing(&mut self, window: &ObjectId) {
        let gone: Vec<_> = self
            .capture
            .orders
            .sessions
            .extract_if(.., |s| matches!(&s.source, Source::Window(id) if id == window))
            .collect();
        for session in gone {
            self.end(&session.object, session.portal);
        }
    }
}
