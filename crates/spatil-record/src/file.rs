//! Writes video and sound to an mp4 that plays whatever happens to the program that writes it.

use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use crate::av::{Codec, Error, Owned, Packet, WRITING, ffi, ok};

/// In pieces while it grows, each complete by itself; a plain mp4 once it is finished.
const FLAGS: &CStr = c"hybrid_fragmented";

/// What the index at the end of a finished file takes: for each packet, and once.
const INDEX_EACH: i64 = 40;
const INDEX_ONCE: i64 = 64 << 10;

pub struct File {
    context: Owned<ffi::AVFormatContext>,
    disk: std::fs::File,
    packets: i64,
}

unsafe extern "C" fn close(context: *mut *mut ffi::AVFormatContext) {
    // SAFETY: called once, by `Owned`, with the context `create` made.
    unsafe {
        ffi::avio_closep(&mut (**context).pb);
        ffi::avformat_free_context(*context);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Track {
    Video,
    Sound,
}

impl File {
    /// Never writes over a file that is there.
    pub fn create(path: &Path, video: &Codec, sound: Option<&Codec>) -> Result<Self, Error> {
        let path = std::path::absolute(path).map_err(|_| Error::new("the file's name", -libc::EINVAL))?;
        let disk = std::fs::File::create_new(&path)
            .map_err(|err| Error::new("making the file", -err.raw_os_error().unwrap_or(libc::EIO)))?;
        let name = CString::new(path.as_os_str().as_bytes()).map_err(|_| Error::new("the file's name", -libc::EINVAL))?;
        // SAFETY: the texts end with a zero, the codecs are open, and the context frees what is made in it.
        unsafe {
            let mut context = ptr::null_mut();
            ok(ffi::avformat_alloc_output_context2(&mut context, ptr::null(), c"mp4".as_ptr(), name.as_ptr()), "the file")?;
            let mut context = Owned::new(context, close, "the file")?;
            for codec in [Some(video), sound].into_iter().flatten() {
                let stream = ffi::avformat_new_stream(context.as_ptr(), ptr::null());
                if stream.is_null() {
                    return Err(Error::new("the file", -libc::ENOMEM));
                }
                ok(ffi::avcodec_parameters_from_context((*stream).codecpar, codec.as_ptr()), "the file")?;
                (*stream).time_base = codec.time_base;
                (*stream).avg_frame_rate = codec.framerate;
            }
            ok(ffi::avio_open(&mut context.pb, name.as_ptr(), ffi::AVIO_FLAG_WRITE as i32), "opening the file")?;
            context.flags |= ffi::AVFMT_FLAG_FLUSH_PACKETS as i32;
            let mut options = ptr::null_mut();
            ffi::av_dict_set(&mut options, c"movflags".as_ptr(), FLAGS.as_ptr(), 0);
            let begun = ffi::avformat_write_header(context.as_ptr(), &mut options);
            ffi::av_dict_free(&mut options);
            ok(begun, "beginning the file")?;
            Ok(Self { context, disk, packets: 0 })
        }
    }

    pub fn write(&mut self, track: Track, packet: &mut Packet, base: ffi::AVRational) -> Result<(), Error> {
        let index = track as i32;
        packet.stream_index = index;
        self.packets += 1;
        // SAFETY: the stream was made in `create`; the packet's data moves into the file's queue.
        unsafe {
            ffi::av_packet_rescale_ts(packet.as_ptr(), base, (**self.context.streams.add(index as usize)).time_base);
            ok(ffi::av_interleaved_write_frame(self.context.as_ptr(), packet.as_ptr()), WRITING)?;
        }
        Ok(())
    }

    /// Makes it a plain mp4. Not called after a write failed: the pieces that are there already play,
    /// and finishing changes the beginning, which ruins them if the end no longer fits.
    pub fn finish(mut self) -> Result<(), Error> {
        self.hold_room()?;
        // SAFETY: the header was written, and nothing is written after this.
        unsafe {
            ok(ffi::av_write_trailer(self.context.as_ptr()), "finishing the file")?;
            ok(ffi::avio_closep(&mut self.context.pb), "closing the file")?;
        }
        // Gives back what was held and not used.
        let _ = self.disk.metadata().and_then(|about| self.disk.set_len(about.len()));
        Ok(())
    }

    fn hold_room(&self) -> Result<(), Error> {
        use std::os::fd::AsRawFd;
        let end = self.disk.metadata().map_or(0, |about| about.len() as i64);
        let bytes = INDEX_ONCE + INDEX_EACH * self.packets;
        // SAFETY: our own file; its length stays as it is.
        let held = unsafe { libc::fallocate(self.disk.as_raw_fd(), libc::FALLOC_FL_KEEP_SIZE, end, bytes) };
        match std::io::Error::last_os_error().raw_os_error() {
            Some(code @ (libc::ENOSPC | libc::EDQUOT)) if held < 0 => Err(Error::new(WRITING, -code)),
            // Or this disk can't promise room, and there is some.
            _ => Ok(()),
        }
    }
}
