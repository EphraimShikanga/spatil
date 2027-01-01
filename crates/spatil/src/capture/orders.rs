//! Pictures apps ask for: each waits for its screen or window, is drawn once, and is handed over.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::{
    ext_image_copy_capture_cursor_session_v1::ExtImageCopyCaptureCursorSessionV1,
    ext_image_copy_capture_frame_v1::ExtImageCopyCaptureFrameV1,
    ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1,
};
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::utils::{Clock, Monotonic, Transform};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::shm::with_buffer_contents_mut;
use spatil_hud::render::snapshot::Readback;

use super::sessions::{CursorSession, SCREEN_AGAIN, Session};
use super::window::WindowPicture;
use super::{Mapped, READBACK_TIMEOUT};
use crate::renderer::FrameDraw;
use crate::renderer::rotate::{piece_matrix, turned};
use crate::redraw::{PICTURE, PICTURE_AGAIN};
use crate::state::SpatilState;

/// How often a picture on the GPU is asked whether it is done.
const POLL_INTERVAL: Duration = Duration::from_millis(1);
/// With no screen drawing for this long, windows are captured on their own clock.
const DARK_AFTER: Duration = Duration::from_millis(100);
const DARK_INTERVAL: Duration = Duration::from_millis(33);
/// Textures and buffers kept for the next picture.
const SPARES: usize = 4;
/// Without a capture for this long, their memory goes back.
const KEEP_SPARES: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Output(String),
    Window(ObjectId),
}

/// Who hears that the picture is ready.
#[derive(Debug, Clone, PartialEq)]
pub enum Asker {
    Session(super::sessions::SessionFrame),
    Screencopy { frame: ZwlrScreencopyFrameV1, damage: bool },
    Own(super::shots::Own),
}

#[derive(Debug)]
pub struct Order {
    pub source: Source,
    /// Of the cursor over `source`, not of `source`.
    pub of_cursor: bool,
    /// `[x, y, w, h]` of the source's upright pixels.
    pub piece: [u32; 4],
    /// The buffer is laid out like the screen's own memory, turned with the monitor.
    pub turned: bool,
    pub cursor: bool,
    /// The buffer's size.
    pub size: (u32, u32),
    /// The app's; None: it stays here, for a file.
    pub buffer: Option<WlBuffer>,
    pub asker: Asker,
    /// Nobody said yes to it yet: it waits.
    pub held: bool,
}

impl Order {
    /// It is filled from output `name`'s frame.
    fn wants(&self, name: &str) -> bool {
        !self.held && !self.of_cursor && matches!(&self.source, Source::Output(output) if output == name)
    }
}

/// What an order is filled from.
pub(super) enum Picture<'a> {
    Frame { texture: &'a wgpu::Texture, view: &'a wgpu::TextureView, size: (u32, u32), transform: Transform },
    Flat(&'a WindowPicture),
    Black,
}

struct Flight {
    order: Order,
    /// None: drawn straight into the app's buffer.
    readback: Option<Readback>,
    texture: Option<wgpu::Texture>,
    mapped: Mapped,
    started: Instant,
    /// When it was drawn, on the monotonic clock.
    at: Duration,
}

struct Master {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

#[derive(Default)]
pub struct Orders {
    pub(super) waiting: Vec<Order>,
    flights: Vec<Flight>,
    pub(super) sessions: Vec<Session>,
    pub(super) cursors: Vec<CursorSession>,
    /// Ended here, and told so with their next frame, or after `TOLD_WITHIN` without one.
    pub(super) ending: Vec<(ExtImageCopyCaptureSessionV1, Instant)>,
    /// Each captured output's frame, before the cursor and night light.
    masters: HashMap<String, Master>,
    textures: Vec<wgpu::Texture>,
    readbacks: Vec<Readback>,
    /// Apps' own buffers, to draw into.
    drawables: HashMap<ObjectId, wgpu::Texture>,
    polling: bool,
    spares_watched: bool,
    dark: bool,
    used_at: Option<Instant>,
}

impl Orders {
    /// Something is being captured, or was asked for.
    pub fn busy(&self) -> bool {
        !(self.sessions.is_empty() && self.waiting.is_empty() && self.flights.is_empty() && self.cursors.is_empty() && self.ending.is_empty())
    }

    pub fn forget_buffer(&mut self, buffer: &ObjectId) {
        self.drawables.remove(buffer);
    }

    /// The asker is gone: its order is not drawn.
    pub fn forget(&mut self, asker: impl Fn(&Asker) -> bool) {
        self.waiting.retain(|order| !asker(&order.asker));
    }

    /// Every order of `asker`, those being drawn too.
    pub(super) fn drain(&mut self, asker: impl Fn(&Asker) -> bool) -> Vec<Order> {
        let mut out = self.take(|order| asker(&order.asker));
        out.extend(self.flights.extract_if(.., |flight| asker(&flight.order.asker)).map(|flight| flight.order));
        out
    }

    /// The app waits for a picture of this session now.
    pub(super) fn awaits(&self, session: &ExtImageCopyCaptureSessionV1) -> bool {
        let orders = self.waiting.iter().chain(self.flights.iter().map(|flight| &flight.order));
        orders.into_iter().any(|order| matches!(&order.asker, Asker::Session(a) if a.session == *session))
    }

    pub(super) fn captures(&self, window: &ObjectId) -> bool {
        self.sessions.iter().any(|s| !s.of_cursor && matches!(&s.source, Source::Window(id) if id == window))
    }

    /// A texture of `size` to draw a picture into.
    pub(super) fn blank(&mut self, gpu: &crate::renderer::WgpuState, size: (u32, u32)) -> wgpu::Texture {
        match self.textures.iter().position(|t| size_of(t) == size) {
            Some(spare) => self.textures.swap_remove(spare),
            None => target_texture(&gpu.device, gpu.format, size),
        }
    }

    /// Keeps `texture` for the next picture.
    pub(super) fn spare(&mut self, texture: wgpu::Texture) {
        if self.textures.len() < SPARES {
            self.textures.push(texture);
        }
    }

    pub(super) fn take(&mut self, wanted: impl Fn(&Order) -> bool) -> Vec<Order> {
        self.waiting.extract_if(.., |order| wanted(order)).collect()
    }

    pub fn session(&self, object: &ExtImageCopyCaptureSessionV1) -> Option<&Session> {
        self.sessions.iter().find(|s| s.object == *object)
    }

    /// You said yes to it.
    pub(super) fn let_go(&mut self, object: &ExtImageCopyCaptureSessionV1) {
        for session in self.sessions.iter_mut().filter(|s| s.object == *object) {
            session.held = false;
        }
        for order in &mut self.waiting {
            order.held &= !matches!(&order.asker, Asker::Session(a) if a.session == *object);
        }
    }

    pub fn end_session(&mut self, object: &ExtImageCopyCaptureSessionV1) {
        self.sessions.retain(|s| s.object != *object);
        self.ending.retain(|(ending, _)| ending != object);
    }

    /// False: the session's last frame is still there.
    pub fn begin_frame(&mut self, session: &ExtImageCopyCaptureSessionV1, frame: ExtImageCopyCaptureFrameV1) -> bool {
        // Stopped: its frames only fail.
        let Some(session) = self.sessions.iter_mut().find(|s| s.object == *session) else { return true };
        if session.frame.is_some() && !session.portal {
            return false;
        }
        // The portal's backend leaves a frame behind when its stream pauses. An error would end
        // everything it shares, and an answer to the old frame would be taken for the new one's.
        if let Some(left) = session.frame.replace(frame) {
            // What the stream held is lost with the pause, so even a still window is drawn again.
            session.dirty = true;
            let of_left = |order: &Order| matches!(&order.asker, Asker::Session(a) if a.frame == left);
            self.waiting.retain(|order| !of_left(order));
            self.flights.retain(|flight| !of_left(&flight.order));
        }
        true
    }

    pub fn end_frame(&mut self, frame: &ExtImageCopyCaptureFrameV1) {
        for session in &mut self.sessions {
            session.frame.take_if(|f| f == frame);
        }
        self.forget(|asker| matches!(asker, Asker::Session(a) if a.frame == *frame));
    }

    pub fn begin_cursor(&mut self, cursor: CursorSession) {
        self.cursors.push(cursor);
    }

    pub fn end_cursor(&mut self, object: &ExtImageCopyCaptureCursorSessionV1) {
        self.cursors.retain(|c| c.object != *object);
    }

    /// What a cursor session is over, the first time; `Err`: it was already asked for.
    pub fn cursor_source(&mut self, object: &ExtImageCopyCaptureCursorSessionV1) -> Option<Result<Source, ()>> {
        let cursor = self.cursors.iter_mut().find(|c| c.object == *object)?;
        Some(match std::mem::replace(&mut cursor.given, true) {
            true => Err(()),
            false => Ok(cursor.source.clone()),
        })
    }

    /// Output `name` is drawn anew. A session that has no order waiting would miss it.
    fn touch_output(&mut self, name: &str) {
        for session in &mut self.sessions {
            session.dirty |= !session.of_cursor && matches!(&session.source, Source::Output(output) if output == name);
        }
    }

    /// The session's source looks different now.
    pub(super) fn touch(&mut self, window: &ObjectId) {
        for session in &mut self.sessions {
            if !session.of_cursor && matches!(&session.source, Source::Window(id) if id == window) {
                session.dirty = true;
            }
        }
    }
}

fn target_texture(device: &wgpu::Device, format: wgpu::TextureFormat, (width, height): (u32, u32)) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("capture target"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn size_of(texture: &wgpu::Texture) -> (u32, u32) {
    (texture.width(), texture.height())
}

/// Copies `rows` of a readback into an app's shared memory.
fn write_shm(buffer: &WlBuffer, bytes: &[u8], width: u32, height: u32, padded_row: u32) -> Result<(), String> {
    with_buffer_contents_mut(buffer, |ptr, len, data| {
        let (stride, offset) = (data.stride as usize, data.offset as usize);
        let row = width as usize * 4;
        let end = offset + stride * (height as usize).saturating_sub(1) + row;
        if (data.width, data.height) != (width as i32, height as i32) || stride < row || end > len {
            return Err("the buffer changed".to_string());
        }
        for (y, from) in bytes.chunks(padded_row as usize).take(height as usize).enumerate() {
            // SAFETY: `ptr` is valid for `len` bytes in this closure, the last row ends at `end`,
            // checked above, and `bytes` is our own mapping.
            unsafe { std::ptr::copy_nonoverlapping(from.as_ptr(), ptr.add(offset + y * stride), row) };
        }
        Ok(())
    })
    .map_err(|e| format!("shared memory: {e}"))?
}

/// The buffer holds one picture of `size`, in a format we draw.
pub fn buffer_fits(buffer: &WlBuffer, size: (u32, u32)) -> bool {
    use smithay::backend::allocator::{Buffer as _, Fourcc};
    use smithay::reexports::wayland_server::protocol::wl_shm::Format;
    if let Ok(dmabuf) = get_dmabuf(buffer) {
        return (dmabuf.width(), dmabuf.height()) == size
            && matches!(dmabuf.format().code, Fourcc::Argb8888 | Fourcc::Xrgb8888);
    }
    smithay::wayland::shm::with_buffer_contents(buffer, |_, _, data| {
        (data.width as u32, data.height as u32) == size
            && data.stride >= data.width * 4
            && matches!(data.format, Format::Argb8888 | Format::Xrgb8888)
    })
    .unwrap_or(false)
}

impl SpatilState {
    pub fn order_picture(&mut self, order: Order) {
        if !self.note_asked(&order) {
            return self.picture_failed(order, false);
        }
        self.wake_for(&order);
        self.capture.orders.waiting.push(order);
        self.capture.orders.used_at = Some(Instant::now());
        self.watch_the_dark();
    }

    /// Has a frame drawn for an order that needn't wait for something to change.
    fn wake_for(&mut self, order: &Order) {
        let session = self.session_of(&order.asker);
        let now = !order.held
            && match &order.asker {
                Asker::Own(_) => true,
                Asker::Screencopy { damage, .. } => !damage,
                Asker::Session(_) => session.is_some_and(|s| s.dirty),
            };
        let later = match &order.asker {
            // It waits for a change, but a recorder can't be stopped while it waits.
            Asker::Screencopy { .. } => Some(Instant::now() + SCREEN_AGAIN),
            _ => session.and_then(|session| session.asked_again_at()),
        }
        .filter(|_| !order.held && !now);
        if now {
            self.wake_source(&order.source.clone(), PICTURE);
        } else if let Some(at) = later {
            self.wake_at(at, PICTURE_AGAIN);
        }
    }

    /// A screen, or whichever is on for a window: its picture is drawn with any frame.
    pub(crate) fn wake_source(&mut self, source: &Source, why: &'static str) {
        let index = match source {
            Source::Output(name) => self.outputs.index_of(name),
            Source::Window(_) => (0..self.outputs.len()).find(|i| self.can_draw(*i)),
        };
        if let Some(index) = index {
            self.wake_output(index, why);
        }
    }

    /// The screen's next frame is wanted by an app too.
    fn wanted(&self, index: usize) -> bool {
        let Some(slot) = self.outputs.get(index) else { return false };
        slot.power.on
            && !self.session_locked()
            && self.capture.orders.waiting.iter().any(|o| o.wants(slot.name()))
    }

    /// Draws output `index` once for its screen and for every app that waits for it. None: no app
    /// does.
    pub(crate) fn draw_shared(&mut self, index: usize, view: &wgpu::TextureView) -> Option<FrameDraw> {
        let name = self.outputs.get(index)?.name().to_string();
        let apart = self.keeps_apart(&name);
        if self.capture.orders.busy() && !self.picture_is_due(&name) {
            return None;
        }
        if apart || self.outputs.get(index).is_some_and(|slot| slot.painting.news()) {
            self.capture.orders.touch_output(&name);
        }
        if !self.wanted(index) {
            return None;
        }
        let (size, transform) = self.outputs.get(index).map(|s| (s.render_size, s.transform))?;
        let gpu = &self.wgpu_state;
        let kept = self.capture.orders.masters.remove(&name).filter(|m| size_of(&m.texture) == size);
        let master = kept.unwrap_or_else(|| {
            let texture = target_texture(&gpu.device, gpu.format, size);
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            Master { texture, view }
        });
        let mut frame = self.with_target(index, &master.view, false, |gpu, world, target| gpu.render(world, target))?;
        match apart {
            true => frame = self.draw_turned(index, view),
            false => (frame.cursor, frame.night_light) = self.show_master(index, &master, size, view),
        }

        let mut orders = self.capture.orders.take(|o| o.wants(&name));
        orders.sort_by_key(|order| order.cursor);
        let mut painted = false;
        for order in orders {
            if order.cursor && !std::mem::replace(&mut painted, true) {
                self.with_target(index, &master.view, true, |gpu, _, target| {
                    let cursor = gpu.cursor_plane_draw.clone().or_else(|| gpu.cursor_draw.clone());
                    gpu.paint_over(target, cursor, false)
                });
            }
            self.fill_order(order, &Picture::Frame { texture: &master.texture, view: &master.view, size, transform });
        }
        self.capture.orders.masters.insert(name, master);
        Some(frame)
    }

    /// Puts an output's frame on its screen, with the cursor and night light over it. Whether those were drawn.
    fn show_master(&mut self, index: usize, master: &Master, size: (u32, u32), view: &wgpu::TextureView) -> (bool, bool) {
        let upright = self.outputs.get_mut(index).and_then(|s| s.rotated.take());
        let screen = upright.as_ref().map_or(view, |rotated| &rotated.view);
        let gpu = &self.wgpu_state;
        let whole = piece_matrix(Transform::Normal, [0, 0, size.0, size.1], size);
        gpu.rotate_pipeline.copy(&gpu.device, &gpu.queue, &master.view, whole, screen);
        let shown = self.with_target(index, screen, true, |gpu, _, target| {
            let cursor = gpu.cursor_draw.clone();
            gpu.paint_over(target, cursor, true)
        });
        if let Some(rotated) = &upright {
            let gpu = &self.wgpu_state;
            gpu.rotate_pipeline.draw(&gpu.device, &gpu.queue, rotated, view);
        }
        if let Some(slot) = self.outputs.get_mut(index) {
            slot.rotated = upright;
        }
        shown.unwrap_or_default()
    }

    /// After an output's frame, or in the dark: windows that changed, and black for what may not
    /// be seen.
    pub(crate) fn serve_pictures(&mut self) {
        if !self.capture.orders.busy() {
            return;
        }
        self.refresh_sessions();
        let locked = self.session_locked();
        for order in std::mem::take(&mut self.capture.orders.waiting) {
            if order.held {
                self.capture.orders.waiting.push(order);
                continue;
            }
            let session = self.session_of(&order.asker);
            let dark = locked
                || matches!(&order.source, Source::Output(name) if self.outputs.by_name(name).is_some_and(|s| !s.power.on));
            if dark {
                match session.is_none_or(|s| !s.black) {
                    true => self.fill_order(order, &Picture::Black),
                    false => self.capture.orders.waiting.push(order),
                }
                continue;
            }
            match self.due_picture(&order) {
                Some(picture) => self.fill_order(order, &Picture::Flat(&picture)),
                None => self.capture.orders.waiting.push(order),
            }
        }
    }

    /// Draws or copies `picture` into what `order` gave, and sends it on its way.
    pub(super) fn fill_order(&mut self, order: Order, picture: &Picture) {
        if order.buffer.as_ref().is_some_and(|buffer| !buffer.is_alive() || !buffer_fits(buffer, order.size)) {
            return self.picture_failed(order, true);
        }
        if let Picture::Flat(flat) = picture
            && flat.size != order.size
        {
            return self.picture_failed(order, true);
        }
        self.session_filled(&order.asker, matches!(picture, Picture::Black));
        let mapped: Mapped = Arc::new(Mutex::new(None));
        let done = mapped.clone();
        let started = Instant::now();
        let at = Duration::from(Clock::<Monotonic>::new().now());
        self.capture.orders.used_at = Some(started);

        if let Some(buffer) = &order.buffer
            && let Ok(dmabuf) = get_dmabuf(buffer)
        {
            let key = buffer.id();
            if !self.capture.orders.drawables.contains_key(&key) {
                match self.wgpu_state.import_drawable(dmabuf) {
                    Ok(texture) => _ = self.capture.orders.drawables.insert(key.clone(), texture),
                    Err(why) => {
                        tracing::warn!("capture: {why}");
                        return self.picture_failed(order, true);
                    }
                }
            }
            let view = self.capture.orders.drawables[&key].create_view(&wgpu::TextureViewDescriptor::default());
            self.draw_picture(&order, picture, &view);
            self.wgpu_state.queue.on_submitted_work_done(move || {
                if let Ok(mut done) = done.lock() {
                    *done = Some(Ok(()));
                }
            });
            self.capture.orders.flights.push(Flight { order, readback: None, texture: None, mapped, started, at });
            return self.watch_flights();
        }

        let (device, format) = (self.wgpu_state.device.clone(), self.wgpu_state.format);
        let orders = &mut self.capture.orders;
        let readback = match orders.readbacks.iter().position(|r| (r.width, r.height) == order.size && r.format == format) {
            Some(spare) => orders.readbacks.swap_remove(spare),
            None => Readback::new(&device, order.size.0, order.size.1, format),
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("capture copy") });
        let straight = match picture {
            Picture::Frame { texture, transform, .. } if !order.turned || *transform == Transform::Normal => Some(*texture),
            _ => None,
        };
        let texture = match straight {
            Some(frame) => {
                readback.copy_piece(&mut encoder, frame, (order.piece[0], order.piece[1]));
                None
            }
            None => {
                let texture = orders.blank(&self.wgpu_state, order.size);
                self.draw_picture(&order, picture, &texture.create_view(&wgpu::TextureViewDescriptor::default()));
                readback.copy_from(&mut encoder, &texture);
                Some(texture)
            }
        };
        self.wgpu_state.queue.submit([encoder.finish()]);
        readback.map(move |result| {
            if let Ok(mut done) = done.lock() {
                *done = Some(result.map_err(|e| e.to_string()));
            }
        });
        self.capture.orders.flights.push(Flight { order, readback: Some(readback), texture, mapped, started, at });
        self.watch_flights();
    }

    fn draw_picture(&self, order: &Order, picture: &Picture, view: &wgpu::TextureView) {
        let gpu = &self.wgpu_state;
        match picture {
            Picture::Frame { view: frame, size, transform, .. } => {
                let transform = if order.turned { *transform } else { Transform::Normal };
                gpu.rotate_pipeline.copy(&gpu.device, &gpu.queue, frame, piece_matrix(transform, order.piece, *size), view);
            }
            Picture::Flat(flat) => gpu.draw_flat(&flat.parts, flat.cursor.as_ref(), view, flat.size),
            Picture::Black => gpu.draw_black(view),
        }
    }

    pub(super) fn watch_flights(&mut self) {
        if std::mem::replace(&mut self.capture.orders.polling, true) {
            return;
        }
        let watched = self.loop_handle.insert_source(Timer::from_duration(POLL_INTERVAL), |_, _, state: &mut SpatilState| {
            state.poll_capture();
            state.capture.orders.polling = !state.capture.orders.flights.is_empty() || state.capture.in_flight.is_some();
            match state.capture.orders.polling {
                true => TimeoutAction::ToDuration(POLL_INTERVAL),
                false => {
                    state.watch_spares();
                    TimeoutAction::Drop
                }
            }
        });
        if let Err(err) = watched {
            // The next frame delivers them.
            self.capture.orders.polling = false;
            tracing::warn!("cannot watch captures: {err}");
        }
    }

    /// Hands over the pictures the GPU has finished, without waiting for it.
    pub(crate) fn deliver_pictures(&mut self) {
        if self.capture.orders.flights.is_empty() {
            return;
        }
        let _ = self.wgpu_state.device.poll(wgpu::PollType::Poll);
        for flight in std::mem::take(&mut self.capture.orders.flights) {
            let result = flight.mapped.lock().ok().and_then(|m| m.clone());
            let late = result.is_none() && flight.started.elapsed() > READBACK_TIMEOUT;
            match result {
                None if !late => self.capture.orders.flights.push(flight),
                None => {
                    tracing::warn!("capture: the GPU was not done after {READBACK_TIMEOUT:?}");
                    self.picture_failed(flight.order, false);
                }
                Some(result) => self.deliver(flight, result),
            }
        }
    }

    fn deliver(&mut self, flight: Flight, result: Result<(), String>) {
        let Flight { order, readback, texture, at, .. } = flight;
        let written = result.and_then(|()| match (&readback, &order.buffer, &order.asker) {
            (Some(readback), None, Asker::Own(own)) => {
                let padded = readback.take_padded()?;
                self.develop(own.clone(), padded, readback);
                Ok(())
            }
            (Some(readback), Some(buffer), _) if buffer.is_alive() => {
                readback.with_padded(|bytes| write_shm(buffer, bytes, readback.width, readback.height, readback.padded_row))?
            }
            (Some(_), ..) => Err("the buffer is gone".into()),
            (None, ..) => Ok(()),
        });
        let spares = &mut self.capture.orders;
        if let Some(readback) = readback.filter(|_| written.is_ok() && spares.readbacks.len() < SPARES) {
            spares.readbacks.push(readback);
        }
        if let Some(texture) = texture {
            spares.spare(texture);
        }
        match written {
            Ok(()) => self.picture_ready(order, at),
            Err(why) => {
                tracing::debug!("capture: {why}");
                self.picture_failed(order, false);
            }
        }
    }

    /// What pictures were made with is kept for the next ones, for a while.
    fn watch_spares(&mut self) {
        if std::mem::replace(&mut self.capture.orders.spares_watched, true) {
            return;
        }
        let watched = self.loop_handle.insert_source(Timer::from_duration(KEEP_SPARES), |_, _, state: &mut SpatilState| {
            state.drop_spares();
            state.capture.orders.spares_watched = state.capture.orders.used_at.is_some();
            match state.capture.orders.spares_watched {
                true => TimeoutAction::ToDuration(KEEP_SPARES),
                false => TimeoutAction::Drop,
            }
        });
        if let Err(err) = watched {
            self.capture.orders.spares_watched = false;
            tracing::warn!("cannot time what captures leave: {err}");
        }
    }

    fn drop_spares(&mut self) {
        let orders = &mut self.capture.orders;
        if orders.used_at.is_some_and(|at| at.elapsed() > KEEP_SPARES) {
            orders.used_at = None;
            orders.masters.clear();
            orders.textures.clear();
            orders.readbacks.clear();
        }
    }

    /// Nothing drives a frame while every screen is off; a window may still be captured.
    pub(super) fn watch_the_dark(&mut self) {
        if std::mem::replace(&mut self.capture.orders.dark, true) {
            return;
        }
        let watched = self.loop_handle.insert_source(Timer::from_duration(DARK_AFTER), |_, _, state: &mut SpatilState| {
            if !state.capture.orders.busy() {
                state.capture.orders.dark = false;
                return TimeoutAction::Drop;
            }
            if state.screens_draw() || !state.backend.active() {
                return TimeoutAction::ToDuration(DARK_AFTER);
            }
            state.serve_pictures();
            // No frame's fence covers these reads, so apps' buffers wait here.
            if !state.capture.orders.flights.is_empty() {
                let wait = wgpu::PollType::Wait { submission_index: None, timeout: Some(READBACK_TIMEOUT) };
                let _ = state.wgpu_state.device.poll(wait);
            }
            state.deliver_pictures();
            state.wake_captured_windows();
            TimeoutAction::ToDuration(DARK_INTERVAL)
        });
        if let Err(err) = watched {
            self.capture.orders.dark = false;
            tracing::warn!("cannot time captures: {err}");
        }
    }

    /// The piece of output `name` an app may ask for, in its upright pixels, and the size of a
    /// buffer laid out like the screen's memory. `region` is in the output's own logical pixels.
    pub fn output_piece(&self, name: &str, region: Option<[i32; 4]>) -> Option<([u32; 4], (u32, u32))> {
        let slot = self.outputs.by_name(name)?;
        let piece = match region {
            None => [0, 0, slot.render_size.0, slot.render_size.1],
            Some(region) => clip(region, slot.scale, slot.render_size)?,
        };
        Some((piece, turned((piece[2], piece[3]), slot.transform)))
    }
}

/// `region`'s logical pixels as whole pixels of a screen of `size`; None when none are on it.
pub fn clip(region: [i32; 4], scale: f64, size: (u32, u32)) -> Option<[u32; 4]> {
    let [x, y, w, h] = region.map(f64::from);
    let edge = |v: f64, limit: u32| (v * scale).round().clamp(0.0, f64::from(limit)) as u32;
    let (left, top) = (edge(x, size.0), edge(y, size.1));
    let (right, bottom) = (edge(x + w, size.0), edge(y + h, size.1));
    (right > left && bottom > top).then(|| [left, top, right - left, bottom - top])
}

#[cfg(test)]
#[path = "../tests/capture/orders.rs"]
mod tests;
