//! The mixed sound into AAC, which every phone and chat app plays.

use crate::av::{self, Codec, Error, Frame, Packet, ffi, ok};
use crate::mix::{BLOCK, RATE, Sample};

/// Per second, for both sides together: no difference from the original for most ears.
const BITS: i64 = 160_000;

pub struct Aac {
    codec: Codec,
    frame: Frame,
    packet: Packet,
}

impl Aac {
    pub fn open() -> Result<Self, Error> {
        let mut codec = av::encoder(c"aac").ok_or(Error::new("this ffmpeg has no AAC encoder", -libc::ENOSYS))?;
        codec.sample_rate = RATE as i32;
        codec.sample_fmt = ffi::AVSampleFormat_AV_SAMPLE_FMT_FLTP;
        codec.bit_rate = BITS;
        codec.time_base = ffi::AVRational { num: 1, den: RATE as i32 };
        codec.flags |= ffi::AV_CODEC_FLAG_GLOBAL_HEADER as i32;
        // SAFETY: fills in the layout it is given.
        unsafe { ffi::av_channel_layout_default(&mut codec.ch_layout, 2) };
        av::open(&mut codec, &[])?;
        assert_eq!(codec.frame_size as usize, BLOCK);
        let mut frame = av::frame()?;
        frame.format = codec.sample_fmt;
        frame.sample_rate = codec.sample_rate;
        frame.nb_samples = codec.frame_size;
        // SAFETY: as above; the frame says what it holds before it gets the room for it.
        unsafe {
            ffi::av_channel_layout_default(&mut frame.ch_layout, 2);
            ok(ffi::av_frame_get_buffer(frame.as_ptr(), 0), "a frame of sound")?;
        }
        Ok(Self { codec, frame, packet: av::packet()? })
    }

    pub fn codec(&self) -> &Codec {
        &self.codec
    }

    pub fn give(
        &mut self,
        at: i64,
        block: &[Sample; BLOCK],
        out: &mut dyn FnMut(&mut Packet) -> Result<(), Error>,
    ) -> Result<(), Error> {
        // SAFETY: two planes of `BLOCK` floats each, ours alone after `make_writable`.
        unsafe {
            ok(ffi::av_frame_make_writable(self.frame.as_ptr()), "a frame of sound")?;
            for side in 0..2 {
                let plane = std::slice::from_raw_parts_mut(self.frame.data[side].cast::<f32>(), BLOCK);
                for (to, from) in plane.iter_mut().zip(block) {
                    *to = from[side];
                }
            }
        }
        self.frame.pts = at;
        av::encode(&mut self.codec, Some(&self.frame), &mut self.packet, out)
    }

    pub fn finish(&mut self, out: &mut dyn FnMut(&mut Packet) -> Result<(), Error>) -> Result<(), Error> {
        av::encode(&mut self.codec, None, &mut self.packet, out)
    }
}
