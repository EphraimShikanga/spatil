//! zwlr_screencopy_v1: pictures of a screen, for the tools that do not know the newer protocol.

use std::sync::atomic::{AtomicBool, Ordering};

use smithay::backend::allocator::Fourcc;
use smithay::output::Output;
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::{
    zwlr_screencopy_frame_v1::{self as frame, Flags, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::{self as manager, ZwlrScreencopyManagerV1},
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use super::image_copy_capture::trusted_global;
use crate::capture::orders::{Asker, Order, Source, buffer_fits};
use crate::state::SpatilState;
use crate::state::client::trusted;

pub const NO_FLAGS: Flags = Flags::empty();

pub fn create_global(display_handle: &DisplayHandle) {
    display_handle.create_global::<SpatilState, ZwlrScreencopyManagerV1, ()>(3, ());
}

/// What a frame is of; None: nothing is there, and it has failed.
pub struct FrameData {
    of: Option<Wanted>,
    used: AtomicBool,
}

struct Wanted {
    output: String,
    piece: [u32; 4],
    size: (u32, u32),
    cursor: bool,
}

trusted_global!(ZwlrScreencopyManagerV1);

impl SpatilState {
    fn begin_screencopy(
        &mut self,
        frame: New<ZwlrScreencopyFrameV1>,
        output: &WlOutput,
        region: Option<[i32; 4]>,
        cursor: bool,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let of = Output::from_resource(output).map(|o| o.name()).and_then(|output| {
            let (piece, size) = self.output_piece(&output, region)?;
            Some(Wanted { output, piece, size, cursor })
        });
        let size = of.as_ref().map(|w| w.size);
        let frame = data_init.init(frame, FrameData { of, used: AtomicBool::new(false) });
        let Some((width, height)) = size else { return frame.failed() };
        frame.buffer(wl_shm::Format::Xrgb8888, width, height, width * 4);
        if frame.version() >= 3 {
            if !self.wgpu_state.draw_modifiers.is_empty() {
                frame.linux_dmabuf(Fourcc::Xrgb8888 as u32, width, height);
            }
            frame.buffer_done();
        }
    }
}

impl Dispatch<ZwlrScreencopyManagerV1, ()> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        _manager: &ZwlrScreencopyManagerV1,
        request: manager::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            manager::Request::CaptureOutput { frame, overlay_cursor, output } => {
                state.begin_screencopy(frame, &output, None, overlay_cursor != 0, data_init);
            }
            manager::Request::CaptureOutputRegion { frame, overlay_cursor, output, x, y, width, height } => {
                state.begin_screencopy(frame, &output, Some([x, y, width, height]), overlay_cursor != 0, data_init);
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, FrameData> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        object: &ZwlrScreencopyFrameV1,
        request: frame::Request,
        data: &FrameData,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let (buffer, damage) = match request {
            frame::Request::Copy { buffer } => (buffer, false),
            frame::Request::CopyWithDamage { buffer } => (buffer, true),
            _ => return,
        };
        if data.used.swap(true, Ordering::Relaxed) {
            return object.post_error(frame::Error::AlreadyUsed, "this frame was already copied");
        }
        let Some(wanted) = &data.of else { return object.failed() };
        if !buffer_fits(&buffer, wanted.size) {
            return object.post_error(frame::Error::InvalidBuffer, "the buffer is not the size and format announced");
        }
        // The mode may have changed since: its picture would no longer be this one.
        let still = state.outputs.by_name(&wanted.output).is_some_and(|slot| {
            wanted.piece[0] + wanted.piece[2] <= slot.render_size.0 && wanted.piece[1] + wanted.piece[3] <= slot.render_size.1
        });
        if !still {
            return object.failed();
        }
        state.order_picture(Order {
            source: Source::Output(wanted.output.clone()),
            of_cursor: false,
            piece: wanted.piece,
            turned: true,
            cursor: wanted.cursor,
            size: wanted.size,
            buffer: Some(buffer),
            asker: Asker::Screencopy { frame: object.clone(), damage },
            held: false,
        });
    }

    fn destroyed(state: &mut Self, _client: ClientId, object: &ZwlrScreencopyFrameV1, _data: &FrameData) {
        state.capture.orders.forget(|asker| matches!(asker, Asker::Screencopy { frame, .. } if frame == object));
    }
}
