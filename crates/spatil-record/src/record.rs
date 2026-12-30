//! The thread that turns pictures and sounds into the file, in the order they come.

use std::ops::Range;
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
/// How long a sound may be away before the person is told. One that is pulled out only falls silent.
const SILENT_NS: i64 = 3_000_000_000;

/// Every `at` is in nanoseconds of the monotonic clock, which Spatil and PipeWire both use.
pub enum Work {
    Picture { pool: Arc<Pool>, index: usize, at: i64 },
    /// The screen stood still: the last picture still holds.
    Still { at: i64 },
    Sound { index: usize, at: i64, samples: Vec<Sample> },
    /// One sound ended by itself; None: all of them.
    SoundLost(Option<usize>),
    /// Every sound is silence from `at` on, until `Aloud`.
    Quiet { at: i64 },
    Aloud { at: i64 },
    Stop { at: i64 },
}

pub enum News {
    Free,
    SoundLost(Option<usize>),
    /// Nothing has come from this sound since the beginning.
    Silent(usize),
    /// One that was told to be away is heard after all.
    SoundBack(usize),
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
    quiet: Quiet,
}

/// The times in which nothing may be heard.
#[derive(Default)]
pub struct Quiet(Vec<Range<i64>>);

impl Quiet {
    fn begin(&mut self, at: i64) {
        if self.0.last().is_none_or(|last| last.end != i64::MAX) {
            self.0.push(at..i64::MAX);
        }
    }

    fn end(&mut self, at: i64) {
        if let Some(last) = self.0.last_mut().filter(|last| last.end == i64::MAX) {
            last.end = at;
        }
    }

    /// `at`: when the first of `samples` was heard.
    fn hush(&self, at: i64, samples: &mut [Sample]) {
        for time in &self.0 {
            let place = |time: i64| (i128::from(time) - i128::from(at)) * i128::from(RATE) / 1_000_000_000;
            let [from, until] = [place(time.start), place(time.end)].map(|place| place.clamp(0, samples.len() as i128) as usize);
            samples[from..until.max(from)].fill([0.0; 2]);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Heard {
    last: Option<i64>,
    /// And the person was told so.
    away: bool,
}

impl Heard {
    /// Whether it was away.
    fn hear(&mut self, at: i64) -> bool {
        self.last = Some(at);
        std::mem::take(&mut self.away)
    }

    /// What to tell of number `index`, once.
    fn leave(&mut self, index: usize) -> Option<News> {
        let told = std::mem::replace(&mut self.away, true);
        (!told).then_some(if self.last.is_some() { News::SoundLost(Some(index)) } else { News::Silent(index) })
    }

    fn check(&mut self, index: usize, begin: i64, now: i64) -> Option<News> {
        if now - self.last.unwrap_or(begin) > SILENT_NS { self.leave(index) } else { None }
    }
}

impl Recorder {
    pub fn new(path: &Path, video: Encoder, sounds: usize, begin: i64) -> Result<Self, Error> {
        let sound = if sounds > 0 { Some((Mixer::new(sounds)?, Aac::open()?)) } else { None };
        let file = File::create(path, video.codec(), sound.as_ref().map(|(_, aac)| aac.codec()))?;
        Ok(Self { file, video, sound, begin, last: -1, last_key: None, shown: None, sounds: vec![Heard::default(); sounds], quiet: Quiet::default() })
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
                Work::Sound { index, at, mut samples } => {
                    self.quiet.hush(at, &mut samples);
                    self.hear(index, at, &samples, news)
                }
                Work::Quiet { at } => {
                    self.quiet.begin(at);
                    Ok(())
                }
                Work::Aloud { at } => {
                    self.quiet.end(at);
                    Ok(())
                }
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
        for (index, sound) in self.sounds.iter_mut().enumerate() {
            sound.check(index, self.begin, at).into_iter().for_each(news);
        }
    }

    fn lost(&mut self, index: Option<usize>, news: &dyn Fn(News)) {
        match index {
            Some(index) => self.sounds[index].leave(index).into_iter().for_each(news),
            None => {
                self.sounds.iter_mut().for_each(|sound| sound.away = true);
                news(News::SoundLost(None));
            }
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

    fn hear(&mut self, index: usize, at: i64, samples: &[Sample], news: &dyn Fn(News)) -> Result<(), Error> {
        if self.sounds[index].hear(at) {
            news(News::SoundBack(index));
        }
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

#[cfg(test)]
#[path = "tests/record.rs"]
mod tests;
