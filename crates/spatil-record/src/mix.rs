//! Sounds with clocks of their own onto one timeline, the pictures', and mixed.

use std::collections::VecDeque;
use std::ffi::c_int;
use std::ptr;

use crate::av::{Error, Owned, ffi, ok};

pub const RATE: i64 = 48_000;
/// Left and right.
pub type Sample = [f32; 2];
/// As many as an AAC packet takes.
pub const BLOCK: usize = 1024;

/// Takes a block and the place of its first sample.
pub type Out<'a> = &'a mut dyn FnMut(i64, &[Sample; BLOCK]) -> Result<(), Error>;

/// How far a sound may be from its place before it is put there at once: a gap, not a slow clock.
const JUMP: i64 = RATE / 20;
/// How long a sound that says nothing is waited for before the mix goes on without it.
const LATE: i64 = RATE / 2;
/// Seconds over which its distance is averaged, since one report is a few samples off.
const AVERAGED_OVER: f64 = 2.0;
/// Seconds in which a distance is made up for.
const MADE_UP_IN: f64 = 4.0;
/// Of its speed, at most: no ear hears that.
const MOST_BENT: f64 = 0.002;
/// ffmpeg counts whole samples, so it is told what to add over this many seconds.
const BENT_OVER: f64 = 10.0;

pub struct Mixer {
    tracks: Vec<Track>,
    /// Everything before this is mixed.
    done: i64,
}

struct Track {
    resampler: Owned<ffi::SwrContext>,
    /// The place of the next sample out of the resampler.
    next: i64,
    /// The place just after `waiting`; before it, `next` is a place that was already filled.
    filled: i64,
    waiting: VecDeque<Sample>,
    /// Samples it is behind (or ahead, below zero), averaged.
    behind: f64,
    begun: bool,
}

impl Mixer {
    pub fn new(sounds: usize) -> Result<Self, Error> {
        Ok(Self { tracks: (0..sounds).map(|_| Track::new()).collect::<Result<_, _>>()?, done: 0 })
    }

    /// `at`: the place of the first of `samples` by the pictures' clock; below zero, before the first picture.
    pub fn push(&mut self, sound: usize, at: i64, samples: &[Sample]) -> Result<(), Error> {
        self.tracks[sound].push(at, samples)
    }

    /// Hands on every block that all sounds have filled, or that is too old to wait for.
    pub fn take(&mut self, now: i64, out: Out) -> Result<(), Error> {
        let filled = self.tracks.iter().map(|track| track.filled).min().unwrap_or(now);
        self.mix_to(filled.max(now - LATE), out)
    }

    /// Everything up to `end`, the last block filled up with silence.
    pub fn finish(&mut self, end: i64, out: Out) -> Result<(), Error> {
        self.mix_to(end + BLOCK as i64 - 1, out)
    }

    fn mix_to(&mut self, end: i64, out: Out) -> Result<(), Error> {
        while self.done + BLOCK as i64 <= end {
            let mut block = [[0.0; 2]; BLOCK];
            let after = self.done + BLOCK as i64;
            for track in &mut self.tracks {
                track.add_to(&mut block, after);
            }
            for side in block.iter_mut().flatten() {
                *side = softened(*side);
            }
            out(self.done, &block)?;
            self.done = after;
        }
        Ok(())
    }
}

/// Two loud sounds together are bent below full scale instead of cut off at it.
fn softened(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    if x.abs() <= KNEE { x } else { x.signum() * (KNEE + (1.0 - KNEE) * ((x.abs() - KNEE) / (1.0 - KNEE)).tanh()) }
}

impl Track {
    fn new() -> Result<Self, Error> {
        // SAFETY: the layout is filled in before it is read, the texts end with a zero, and the
        // context is checked for null.
        let resampler = unsafe {
            let mut stereo = std::mem::zeroed::<ffi::AVChannelLayout>();
            ffi::av_channel_layout_default(&mut stereo, 2);
            let (format, rate) = (ffi::AVSampleFormat_AV_SAMPLE_FMT_FLT, RATE as c_int);
            let mut context = ptr::null_mut();
            ok(
                ffi::swr_alloc_set_opts2(&mut context, &stereo, format, rate, &stereo, format, rate, 0, ptr::null_mut()),
                "the sound's clock",
            )?;
            let context = Owned::new(context, ffi::swr_free, "the sound's clock")?;
            // Else it copies while the rates are equal, and can't bend.
            ok(ffi::av_opt_set(context.as_ptr().cast(), c"flags".as_ptr(), c"res".as_ptr(), 0), "the sound's clock")?;
            ok(ffi::swr_init(context.as_ptr()), "the sound's clock")?;
            context
        };
        Ok(Self { resampler, next: 0, filled: 0, waiting: VecDeque::new(), behind: 0.0, begun: false })
    }

    fn push(&mut self, at: i64, samples: &[Sample]) -> Result<(), Error> {
        let context = self.resampler.as_ptr();
        // SAFETY: the resampler is initialised, and the buffers are as long as the counts say.
        unsafe {
            let inside = ffi::swr_get_delay(context, RATE);
            let behind = at - (self.next + inside);
            if !self.begun || behind.abs() > JUMP {
                ffi::swr_close(context);
                ok(ffi::swr_init(context), "the sound's clock")?;
                self.begun = true;
                self.behind = 0.0;
                self.go_to(at);
            } else {
                let share = (samples.len() as f64 / (AVERAGED_OVER * RATE as f64)).min(1.0);
                self.behind += (behind as f64 - self.behind) * share;
                let most = MOST_BENT * RATE as f64;
                let more = (self.behind / MADE_UP_IN).clamp(-most, most) * BENT_OVER;
                ok(ffi::swr_set_compensation(context, more.round() as c_int, (BENT_OVER * RATE as f64) as c_int), "the sound's clock")?;
            }
            let mut ready = vec![[0.0; 2]; samples.len() + inside as usize + 256];
            let given = ok(
                ffi::swr_convert(
                    context,
                    [ready.as_mut_ptr().cast::<u8>()].as_ptr().cast_mut().cast(),
                    ready.len() as c_int,
                    [samples.as_ptr().cast::<u8>()].as_ptr().cast_mut().cast(),
                    samples.len() as c_int,
                ),
                "the sound's clock",
            )?;
            self.append(&ready[..given as usize]);
        }
        Ok(())
    }

    fn go_to(&mut self, at: i64) {
        let silence = (at - self.filled).max(0);
        self.waiting.extend(std::iter::repeat_n([0.0; 2], silence as usize));
        self.filled += silence;
        self.next = at;
    }

    fn append(&mut self, samples: &[Sample]) {
        let twice = ((self.filled - self.next).max(0) as usize).min(samples.len());
        self.waiting.extend(&samples[twice..]);
        self.filled += (samples.len() - twice) as i64;
        self.next += samples.len() as i64;
    }

    fn add_to(&mut self, block: &mut [Sample; BLOCK], after: i64) {
        let there = self.waiting.len().min(BLOCK);
        for (mixed, sample) in block.iter_mut().zip(self.waiting.drain(..there)) {
            mixed[0] += sample[0];
            mixed[1] += sample[1];
        }
        self.filled = self.filled.max(after);
    }
}

#[cfg(test)]
#[path = "tests/mix.rs"]
mod tests;
