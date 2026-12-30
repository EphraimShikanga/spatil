//! What the rest needs of ffmpeg's libraries: errors, and objects that free themselves.

use std::ffi::{CStr, c_int};
use std::ops::{Deref, DerefMut};
use std::ptr;

#[allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unnecessary_transmutes, clippy::all)]
pub mod ffi {
    include!(concat!(env!("OUT_DIR"), "/ffmpeg.rs"));
}

/// `FFERRTAG('E', 'O', 'F', ' ')`, a macro bindgen can't read.
const END_OF_FILE: c_int = -0x2046_4f45;

/// What `Error::writing` knows a refusing disk by.
pub const WRITING: &str = "writing the file";

#[derive(Debug)]
pub struct Error {
    what: &'static str,
    code: c_int,
}

impl Error {
    pub fn new(what: &'static str, code: c_int) -> Self {
        Self { what, code }
    }

    pub fn writing(&self) -> bool {
        self.what == WRITING
    }

    pub fn disk_full(&self) -> bool {
        self.code == -libc::ENOSPC || self.code == -libc::EDQUOT
    }

    /// Nothing more to take now, or ever.
    fn dry(&self) -> bool {
        self.code == -libc::EAGAIN || self.code == END_OF_FILE
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut text = [0; 128];
        // SAFETY: the length is the buffer's, and ffmpeg ends the text with a zero.
        let text = unsafe {
            ffi::av_strerror(self.code, text.as_mut_ptr(), text.len());
            CStr::from_ptr(text.as_ptr())
        };
        write!(f, "{}: {}", self.what, text.to_string_lossy())
    }
}

impl std::error::Error for Error {}

pub fn ok(code: c_int, what: &'static str) -> Result<c_int, Error> {
    if code < 0 { Err(Error::new(what, code)) } else { Ok(code) }
}

/// Whether something was taken; an empty source is not an error.
pub fn taken(code: c_int, what: &'static str) -> Result<bool, Error> {
    match ok(code, what) {
        Ok(_) => Ok(true),
        Err(err) if err.dry() => Ok(false),
        Err(err) => Err(err),
    }
}

/// An ffmpeg object of our own, freed with the function that belongs to its type.
pub struct Owned<T>(*mut T, unsafe extern "C" fn(*mut *mut T));

// SAFETY: ffmpeg's objects aren't tied to a thread, and an `Owned` is the only way to its object.
unsafe impl<T> Send for Owned<T> {}

impl<T> Owned<T> {
    pub fn new(object: *mut T, free: unsafe extern "C" fn(*mut *mut T), what: &'static str) -> Result<Self, Error> {
        if object.is_null() { Err(Error::new(what, -libc::ENOMEM)) } else { Ok(Self(object, free)) }
    }

    pub fn as_ptr(&self) -> *mut T {
        self.0
    }
}

impl<T> Deref for Owned<T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: `new` refuses null, and the object lives as long as `self`.
        unsafe { &*self.0 }
    }
}

impl<T> DerefMut for Owned<T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as in `deref`, and `&mut self` makes it the only access.
        unsafe { &mut *self.0 }
    }
}

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        // SAFETY: made by the library that `self.1` belongs to, and freed once.
        unsafe { (self.1)(&mut self.0) }
    }
}

pub type Frame = Owned<ffi::AVFrame>;
pub type Packet = Owned<ffi::AVPacket>;
pub type Codec = Owned<ffi::AVCodecContext>;
pub type Buffer = Owned<ffi::AVBufferRef>;

pub fn frame() -> Result<Frame, Error> {
    // SAFETY: no arguments; null is checked.
    Owned::new(unsafe { ffi::av_frame_alloc() }, ffi::av_frame_free, "a frame")
}

pub fn packet() -> Result<Packet, Error> {
    // SAFETY: no arguments; null is checked.
    Owned::new(unsafe { ffi::av_packet_alloc() }, ffi::av_packet_free, "a packet")
}

/// The encoder called `name`, not yet opened. None: this ffmpeg was built without it.
pub fn encoder(name: &CStr) -> Option<Codec> {
    // SAFETY: `name` ends with a zero; a codec found is static.
    unsafe {
        let codec = ffi::avcodec_find_encoder_by_name(name.as_ptr());
        (!codec.is_null()).then(|| Owned::new(ffi::avcodec_alloc_context3(codec), ffi::avcodec_free_context, "an encoder").ok())?
    }
}

/// Opens it with `options`; one it doesn't know is an error of ours, so it is refused.
pub fn open(codec: &mut Codec, options: &[(&CStr, &CStr)]) -> Result<(), Error> {
    let mut dict = ptr::null_mut();
    // SAFETY: the texts end with a zero and are copied; the dictionary is freed below.
    unsafe {
        for (key, value) in options {
            ffi::av_dict_set(&mut dict, key.as_ptr(), value.as_ptr(), 0);
        }
        let opened = ok(ffi::avcodec_open2(codec.as_ptr(), ptr::null(), &mut dict), "opening the encoder");
        let unknown = ffi::av_dict_count(dict) > 0;
        ffi::av_dict_free(&mut dict);
        opened?;
        if unknown { Err(Error::new("an option of the encoder", -libc::EINVAL)) } else { Ok(()) }
    }
}

/// Gives `codec` a frame (None: that was the last) and hands on every packet it has ready.
pub fn encode(
    codec: &mut Codec,
    frame: Option<&Frame>,
    packet: &mut Packet,
    out: &mut dyn FnMut(&mut Packet) -> Result<(), Error>,
) -> Result<(), Error> {
    // SAFETY: an opened encoder, and a frame that lives through the call; the encoder keeps references.
    unsafe {
        ok(ffi::avcodec_send_frame(codec.as_ptr(), frame.map_or(ptr::null(), |f| f.as_ptr())), "encoding")?;
        while taken(ffi::avcodec_receive_packet(codec.as_ptr(), packet.as_ptr()), "encoding")? {
            let given = out(packet);
            ffi::av_packet_unref(packet.as_ptr());
            given?;
        }
    }
    Ok(())
}
