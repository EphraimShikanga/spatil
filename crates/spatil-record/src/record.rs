//! The thread that turns pictures and sounds into the file, in the order they come.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use crate::aac::Aac;
use crate::av::{Error, Packet, ffi};
use crate::file::{File, Track};
use crate::mix::{Mixer, RATE, Sample};
use crate::pictures::Pool;
use crate::video::{Encoder, TICKS};

/// A crash loses what came after the last picture that can be shown by itself, so at most this.
const BETWEEN_KEYS: i64 = TICKS as i64;
/// A still picture isn't written again this soon after itself.
const SAME: i64 = TICKS as i64 / 200;
/// How long a sound may take to begin before the person is told that it is missing.
const SILENT_NS: i64 = 3_000_000_000;

/// Every `at` is in nanoseconds of the monotonic clock, which Spatil and PipeWire both use.
pub enum Work {
    Picture { pool: Arc<Pool>, index: usize, at: i64 },
    /// The screen stood still: the last picture still holds.
    Still { at: i64 },
    Sound { index: usize, at: i64, samples: Vec<Sample> },
    /// One sound ended by itself; None: all of them.
    SoundLost(Option<usize>),
    Stop { at: i64 },
}

pub enum News {
    Free,
    SoundLost(Option<usize>),
    /// Nothing has come from this sound since the beginning.
    Silent(usize),
    /// It is over, and this is why if nobody asked for it.
    Ended(Option<Error>),
}

pub struct Recorder {
    file: File,
    video: Encoder,
    sound: Option<(Mixer, Aac)>,
    /// When the first picture was drawn.
    begin: i64,
    last: i64,
    last_key: Option<i64>,
    shown: Option<(Arc<Pool>, usize)>,
    sounds: Vec<Heard>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Heard {
    NotYet,
    /// And the person was told so.
    Missing,
    Yes,
}

impl Recorder {
    pub fn new(path: &Path, video: Encoder, sounds: usize, begin: i64) -> Result<Self, Error> {
        let sound = if sounds > 0 { Some((Mixer::new(sounds)?, Aac::open()?)) } else { None };
        let file = File::create(path, video.codec(), sound.as_ref().map(|(_, aac)| aac.codec()))?;
        Ok(Self { file, video, sound, begin, last: -1, last_key: None, shown: None, sounds: vec![Heard::NotYet; sounds] })
    }

    /// Works until told to stop or something fails. `news` is called from this thread.
    pub fn run(mut self, work: &Receiver<Work>, news: &dyn Fn(News)) {
        let ended = loop {
            let Ok(next) = work.recv() else { break Ok(()) };
            let done = match next {
                Work::Picture { pool, index, at } => self.picture(pool, index, at, news),
                Work::Still { at } => {
                    self.tell_silent(at, news);
                    self.still(at)
                }
                Work::Sound { index, at, samples } => self.hear(index, at, &samples),
                Work::SoundLost(index) => {
                    self.lost(index, news);
                    Ok(())
                }
                Work::Stop { at } => break self.still(at).and_then(|()| self.finish(at)),
            };
            if done.is_err() {
                break done;
            }
        };
        let Self { file, video, sound, shown, .. } = self;
        let ended = match ended {
            Ok(()) => file.finish(),
            Err(err) => {
                // The disk refused, or the encoder did. Only then is the file still fit to be finished.
                if !err.writing() {
                    let _ = file.finish();
                }
                Err(err)
            }
        };
        // Before anyone hears of it: they leave then, and a chip's driver can't be let go twice at once.
        drop((video, sound, shown));
        news(News::Ended(ended.err()));
    }

    fn picture(&mut self, pool: Arc<Pool>, index: usize, at: i64, news: &dyn Fn(News)) -> Result<(), Error> {
        let before = self.shown.replace((pool, index));
        self.show(at)?;
        self.tell_silent(at, news);
        if let Some((pool, index)) = before {
            pool.give_back(index);
            news(News::Free);
        }
        self.mix(at)
    }

    fn tell_silent(&mut self, at: i64, news: &dyn Fn(News)) {
        if at - self.begin > SILENT_NS {
            for index in 0..self.sounds.len() {
                self.missing(index, news);
            }
        }
    }

    fn missing(&mut self, index: usize, news: &dyn Fn(News)) {
        if self.sounds[index] == Heard::NotYet {
            self.sounds[index] = Heard::Missing;
            news(News::Silent(index));
        }
    }

    fn lost(&mut self, index: Option<usize>, news: &dyn Fn(News)) {
        match index {
            // One that never began wasn't there, and is only told once.
            Some(index) if self.sounds[index] != Heard::Yes => self.missing(index, news),
            _ => news(News::SoundLost(index)),
        }
    }

    fn still(&mut self, at: i64) -> Result<(), Error> {
        if self.ticks(at) - self.last > SAME {
            self.show(at)?;
        }
        self.mix(at)
    }

    fn show(&mut self, at: i64) -> Result<(), Error> {
        let Some((pool, index)) = &self.shown else { return Ok(()) };
        let at = self.ticks(at).max(self.last + 1);
        let key = self.last_key.is_none_or(|last| at - last >= BETWEEN_KEYS);
        if key {
            self.last_key = Some(at);
        }
        self.last = at;
        let (file, base) = (&mut self.file, self.video.codec().time_base);
        self.video.give(&pool.picture(*index), at, key, &mut |packet| file.write(Track::Video, packet, base))
    }

    fn hear(&mut self, index: usize, at: i64, samples: &[Sample]) -> Result<(), Error> {
        self.sounds[index] = Heard::Yes;
        let place = self.place(at);
        if let Some((mixer, _)) = &mut self.sound {
            mixer.push(index, place, samples)?;
        }
        self.mix(at)
    }

    fn mix(&mut self, now: i64) -> Result<(), Error> {
        let now = self.place(now);
        let Some((mixer, aac)) = &mut self.sound else { return Ok(()) };
        let mut write = into(&mut self.file);
        mixer.take(now, &mut |at, block| aac.give(at, block, &mut write))
    }

    fn finish(&mut self, now: i64) -> Result<(), Error> {
        let (file, base) = (&mut self.file, self.video.codec().time_base);
        self.video.finish(&mut |packet| file.write(Track::Video, packet, base))?;
        let end = self.place(now);
        let Some((mixer, aac)) = &mut self.sound else { return Ok(()) };
        let mut write = into(&mut self.file);
        mixer.finish(end, &mut |at, block| aac.give(at, block, &mut write))?;
        aac.finish(&mut write)
    }

    fn ticks(&self, at: i64) -> i64 {
        (i128::from(at - self.begin) * i128::from(TICKS) / 1_000_000_000) as i64
    }

    /// In samples since the first picture.
    fn place(&self, at: i64) -> i64 {
        (i128::from(at - self.begin) * i128::from(RATE) / 1_000_000_000) as i64
    }
}

fn into(file: &mut File) -> impl FnMut(&mut Packet) -> Result<(), Error> {
    |packet| file.write(Track::Sound, packet, ffi::AVRational { num: 1, den: RATE as i32 })
}
