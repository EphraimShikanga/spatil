//! ext_image_copy_capture_v1 and its sources: apps capturing a screen, a window or the cursor.

use std::sync::Mutex;
use std::time::Duration;

use smithay::backend::allocator::Fourcc;
use smithay::reexports::wayland_protocols::ext::image_capture_source::v1::server::{
    ext_foreign_toplevel_image_capture_source_manager_v1::{
        self as toplevel_sources, ExtForeignToplevelImageCaptureSourceManagerV1,
    },
    ext_image_capture_source_v1::{self, ExtImageCaptureSourceV1},
    ext_output_image_capture_source_manager_v1::{self as output_sources, ExtOutputImageCaptureSourceManagerV1},
};
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::{
    ext_image_copy_capture_cursor_session_v1::{self as cursor_session, ExtImageCopyCaptureCursorSessionV1},
    ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1, FailureReason},
    ext_image_copy_capture_manager_v1::{self as manager, ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1},
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::{wl_output, wl_shm};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;

use crate::capture::orders::{Asker, Order, Source, buffer_fits};
use crate::capture::sessions::{CursorSession, SessionFrame};
use crate::renderer::WgpuState;
use crate::state::SpatilState;
use crate::state::client::trusted;

pub fn create_globals(display_handle: &DisplayHandle) {
    display_handle.create_global::<SpatilState, ExtOutputImageCaptureSourceManagerV1, ()>(1, ());
    display_handle.create_global::<SpatilState, ExtForeignToplevelImageCaptureSourceManagerV1, ()>(1, ());
    display_handle.create_global::<SpatilState, ExtImageCopyCaptureManagerV1, ()>(1, ());
}

/// A source object's screen or window; None: it was already gone.
pub struct CaptureSource(Option<Source>);

pub struct FrameData {
    session: ExtImageCopyCaptureSessionV1,
    state: Mutex<FrameState>,
}

#[derive(Default)]
struct FrameState {
    buffer: Option<WlBuffer>,
    captured: bool,
}

/// The buffers a session takes: their size, formats, and the GPU that draws into them.
pub fn tell_constraints(session: &ExtImageCopyCaptureSessionV1, (width, height): (u32, u32), gpu: &WgpuState) {
    session.buffer_size(width, height);
    session.shm_format(wl_shm::Format::Xrgb8888);
    session.shm_format(wl_shm::Format::Argb8888);
    if let Some(device) = gpu.main_device_id.filter(|_| !gpu.draw_modifiers.is_empty()) {
        session.dmabuf_device(device.to_ne_bytes().to_vec());
        let modifiers: Vec<u8> = gpu.draw_modifiers.iter().flat_map(|m| u64::from(*m).to_ne_bytes()).collect();
        for format in [Fourcc::Xrgb8888, Fourcc::Argb8888] {
            session.dmabuf_format(format as u32, modifiers.clone());
        }
    }
    session.done();
}

/// `(tv_sec_hi, tv_sec_lo, tv_nsec)`.
pub fn wire_time(at: Duration) -> (u32, u32, u32) {
    let secs = at.as_secs();
    ((secs >> 32) as u32, secs as u32, at.subsec_nanos())
}

impl SpatilState {
    /// The app's buffer holds its picture.
    pub(crate) fn picture_ready(&mut self, order: Order, at: Duration) {
        let (width, height) = order.size;
        let (hi, lo, nanos) = wire_time(at);
        match order.asker {
            Asker::Session(SessionFrame { frame, .. }) => {
                frame.transform(wl_output::Transform::Normal);
                frame.damage(0, 0, width as i32, height as i32);
                frame.presentation_time(hi, lo, nanos);
                frame.ready();
            }
            Asker::Screencopy { frame, damage } => {
                frame.flags(super::screencopy::NO_FLAGS);
                if damage {
                    frame.damage(0, 0, width, height);
                }
                frame.ready(hi, lo, nanos);
            }
            Asker::Own(_) => {}
        }
    }

    pub(crate) fn picture_failed(&mut self, order: Order, wrong_buffer: bool) {
        match order.asker {
            Asker::Session(SessionFrame { frame, .. }) => {
                frame.failed(if wrong_buffer { FailureReason::BufferConstraints } else { FailureReason::Unknown })
            }
            Asker::Screencopy { frame, .. } => frame.failed(),
            Asker::Own(_) => self.shot_failed("the GPU did not hand the picture over".into()),
        }
    }
}

macro_rules! trusted_global {
    ($interface:ty) => {
        impl GlobalDispatch<$interface, ()> for SpatilState {
            fn bind(
                _state: &mut Self,
                _handle: &DisplayHandle,
                _client: &Client,
                resource: New<$interface>,
                _data: &(),
                data_init: &mut DataInit<'_, Self>,
            ) {
                data_init.init(resource, ());
            }

            fn can_view(client: Client, _data: &()) -> bool {
                trusted(&client)
            }
        }
    };
}
pub(super) use trusted_global;

trusted_global!(ExtOutputImageCaptureSourceManagerV1);
trusted_global!(ExtForeignToplevelImageCaptureSourceManagerV1);
trusted_global!(ExtImageCopyCaptureManagerV1);

impl Dispatch<ExtOutputImageCaptureSourceManagerV1, ()> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        _manager: &ExtOutputImageCaptureSourceManagerV1,
        request: output_sources::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let output_sources::Request::CreateSource { source, output } = request {
            data_init.init(source, CaptureSource(state.capture_source_of(&output)));
        }
    }
}

impl Dispatch<ExtForeignToplevelImageCaptureSourceManagerV1, ()> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        _manager: &ExtForeignToplevelImageCaptureSourceManagerV1,
        request: toplevel_sources::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let toplevel_sources::Request::CreateSource { source, toplevel_handle } = request {
            let window = ForeignToplevelHandle::from_resource(&toplevel_handle).and_then(|handle| {
                let wanted = handle.identifier();
                let mut listed = state.foreign_toplevels.iter();
                listed.find(|(_, h)| h.identifier() == wanted).map(|(id, _)| Source::Window(id.clone()))
            });
            data_init.init(source, CaptureSource(window));
        }
    }
}

impl Dispatch<ExtImageCaptureSourceV1, CaptureSource> for SpatilState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _source: &ExtImageCaptureSourceV1,
        _request: ext_image_capture_source_v1::Request,
        _data: &CaptureSource,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

fn source_of(source: &ExtImageCaptureSourceV1) -> Option<Source> {
    source.data::<CaptureSource>().and_then(|s| s.0.clone())
}

impl Dispatch<ExtImageCopyCaptureManagerV1, ()> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        manager: &ExtImageCopyCaptureManagerV1,
        request: manager::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            manager::Request::CreateSession { session, source, options } => {
                let session = data_init.init(session, ());
                let WEnum::Value(options) = options else {
                    return manager.post_error(manager::Error::InvalidOption, "no such option");
                };
                state.begin_capture_session(session, source_of(&source), false, options.contains(Options::PaintCursors));
            }
            manager::Request::CreatePointerCursorSession { session, source, pointer: _ } => {
                let session = data_init.init(session, ());
                if let Some(source) = source_of(&source) {
                    state.capture.orders.begin_cursor(CursorSession::new(session, source));
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureCursorSessionV1, ()> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        object: &ExtImageCopyCaptureCursorSessionV1,
        request: cursor_session::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let cursor_session::Request::GetCaptureSession { session } = request {
            let session = data_init.init(session, ());
            match state.capture.orders.cursor_source(object) {
                Some(Ok(source)) => state.begin_capture_session(session, Some(source), true, false),
                Some(Err(())) => {
                    object.post_error(cursor_session::Error::DuplicateSession, "get_capture_session was already sent")
                }
                None => session.stopped(),
            }
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, object: &ExtImageCopyCaptureCursorSessionV1, _data: &()) {
        state.capture.orders.end_cursor(object);
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        object: &ExtImageCopyCaptureSessionV1,
        request: session::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let session::Request::CreateFrame { frame } = request {
            let data = FrameData { session: object.clone(), state: Mutex::default() };
            let frame = data_init.init(frame, data);
            if !state.capture.orders.begin_frame(object, frame) {
                object.post_error(session::Error::DuplicateFrame, "the last frame was not destroyed");
            }
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, object: &ExtImageCopyCaptureSessionV1, _data: &()) {
        // A frame lives on after its session, so an order already given is still filled.
        state.capture.orders.end_session(object);
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, FrameData> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        object: &ExtImageCopyCaptureFrameV1,
        request: frame::Request,
        data: &FrameData,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        if matches!(request, frame::Request::Destroy) {
            return;
        }
        let Ok(mut own) = data.state.lock() else { return };
        if own.captured {
            return object.post_error(frame::Error::AlreadyCaptured, "this frame was already captured");
        }
        match request {
            frame::Request::AttachBuffer { buffer } => own.buffer = Some(buffer),
            // The whole picture is written every time, so what is out of date does not matter.
            frame::Request::DamageBuffer { x, y, width, height } => {
                if x < 0 || y < 0 || width <= 0 || height <= 0 {
                    object.post_error(frame::Error::InvalidBufferDamage, "damage must be a rectangle on the buffer");
                }
            }
            frame::Request::Capture => {
                let Some(buffer) = own.buffer.take() else {
                    return object.post_error(frame::Error::NoBuffer, "no buffer was attached");
                };
                own.captured = true;
                let Some(session) = state.capture.orders.session(&data.session) else {
                    return object.failed(FailureReason::Stopped);
                };
                if !buffer_fits(&buffer, session.size) {
                    return object.failed(FailureReason::BufferConstraints);
                }
                let order = Order {
                    source: session.source.clone(),
                    of_cursor: session.of_cursor,
                    piece: [0, 0, session.size.0, session.size.1],
                    turned: false,
                    cursor: session.cursor,
                    size: session.size,
                    buffer: Some(buffer),
                    asker: Asker::Session(SessionFrame { frame: object.clone(), session: data.session.clone() }),
                    held: session.held,
                };
                state.order_picture(order);
            }
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, object: &ExtImageCopyCaptureFrameV1, _data: &FrameData) {
        state.capture.orders.end_frame(object);
    }
}

#[cfg(test)]
#[path = "../tests/handlers/image_copy_capture.rs"]
mod tests;
