//! Pictures Spatil copied: it keeps them for whoever pastes, until something else is copied.

use std::fs::File;
use std::io::Write;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;

use smithay::input::Seat;
use smithay::wayland::selection::data_device::set_data_device_selection;
use smithay::wayland::selection::{SelectionHandler, SelectionTarget};

use crate::state::SpatilState;

const PNG: &str = "image/png";
/// An app that stops reading for this long is given up on.
const STALLED_MS: i32 = 10_000;
/// A pipe that is ready takes this much without blocking.
const PIECE: usize = libc::PIPE_BUF;

/// What was copied, as a PNG.
pub type Copied = Arc<Vec<u8>>;

impl SelectionHandler for SpatilState {
    type SelectionUserData = Copied;

    fn send_selection(&mut self, _ty: SelectionTarget, mime: String, fd: OwnedFd, _seat: Seat<Self>, picture: &Copied) {
        if mime != PNG {
            return;
        }
        let picture = picture.clone();
        // A pipe holds far less than a picture, and the app reads it when it likes.
        let paste = move || {
            if let Err(err) = write_all(File::from(fd), &picture) {
                tracing::debug!("a paste ended early: {err}");
            }
        };
        if let Err(err) = std::thread::Builder::new().name("spatil-paste".into()).spawn(paste) {
            tracing::warn!("cannot paste a picture: {err}");
        }
    }
}

fn write_all(mut to: File, bytes: &[u8]) -> std::io::Result<()> {
    for piece in bytes.chunks(PIECE) {
        let mut ready = libc::pollfd { fd: to.as_raw_fd(), events: libc::POLLOUT, revents: 0 };
        // SAFETY: one pollfd, alive for the call.
        match unsafe { libc::poll(&mut ready, 1, STALLED_MS) } {
            0 => return Err(std::io::ErrorKind::TimedOut.into()),
            n if n < 0 => return Err(std::io::Error::last_os_error()),
            _ => to.write_all(piece)?,
        }
    }
    Ok(())
}

impl SpatilState {
    /// Puts a PNG on the clipboard.
    pub(crate) fn copy_picture(&mut self, png: Vec<u8>) {
        let (display, seat) = (self.display_handle.clone(), self.seat.clone());
        set_data_device_selection(&display, &seat, vec![PNG.into()], Arc::new(png));
    }
}

#[cfg(test)]
#[path = "../tests/state/clipboard.rs"]
mod tests;
