//! `spatil-record`: writes a window, an area or a screen of Spatil to an mp4, with sound.

mod aac;
mod asked;
mod av;
mod file;
mod mix;
mod pace;
mod pictures;
mod record;
mod screen;
mod sound;
mod video;

use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use serde_json::json;
use wayland_client::backend::WaylandError;

use asked::{Asked, Encoding, Order};
use pace::Pace;
use pictures::{Chip, Pool};
use record::{News, Recorder, Work};
use screen::{Drawn, Screen};
use video::{Encoder, Kind, Wanted};

/// A still screen gives no pictures; its last one is written again this often, so that a crash
/// keeps the time that passed.
const STILL_NS: i64 = 500_000_000;
/// The recording ends while there is still this much room, for its end and for everybody else.
const ROOM_LEFT: u64 = 200 << 20;
const LOOK_AT_DISK_NS: i64 = 1_000_000_000;

fn main() {
    // Set for one chip on a computer that has two, it would ask the wrong driver for the other.
    // SAFETY: nothing else runs yet.
    unsafe { std::env::remove_var("LIBVA_DRIVER_NAME") };
    // SAFETY: a number. Its warnings are for the log, its reports for nobody.
    unsafe { av::ffi::av_log_set_level(av::ffi::AV_LOG_WARNING as i32) };
    let asked = match asked::read(std::env::args_os().skip(1)) {
        Ok(asked) => asked,
        Err(err) => {
            eprintln!("spatil-record: {err}\n\n{}", asked::HELP);
            std::process::exit(2);
        }
    };
    let done = if asked.list { list() } else { record(&asked) };
    if let Err(err) = &done {
        say(json!({ "what": "failed", "why": err }));
    }
    leave(done.is_err())
}

/// At once: the libraries' own goodbyes would run while the sound thread still uses them.
fn leave(failed: bool) -> ! {
    // SAFETY: the file is closed, and what was said is written line by line.
    unsafe { libc::_exit(failed.into()) }
}

/// One line for whoever started us.
fn say(line: serde_json::Value) {
    use std::io::Write;
    // Nobody may be listening any more, and the recording goes on all the same.
    let _ = writeln!(std::io::stdout(), "{line}");
}

/// Something that doesn't end it. `about` is processor, sound, computer or microphone.
fn note(about: &str, text: &str) {
    say(json!({ "what": "note", "about": about, "text": text }));
}

fn list() -> Result<(), String> {
    for (kind, id, title) in Screen::connect()?.offers() {
        say(json!({ "what": kind, "id": id, "title": title }));
    }
    Ok(())
}

pub fn now() -> i64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: fills in the struct it is given.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
    time.tv_sec * 1_000_000_000 + time.tv_nsec
}

/// Readable once someone asks us to stop. Before any thread is made, so that all of them leave
/// the signals to it.
fn stop_signals() -> std::io::Result<OwnedFd> {
    // SAFETY: a set of our own; the new descriptor is ours.
    unsafe {
        let mut signals = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::sigaddset(&mut signals, signal);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &signals, std::ptr::null_mut());
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
        owned(libc::signalfd(-1, &signals, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK))
    }
}

fn owned(fd: i32) -> std::io::Result<OwnedFd> {
    // SAFETY: just made, and nobody else has it.
    if fd < 0 { Err(std::io::Error::last_os_error()) } else { Ok(unsafe { OwnedFd::from_raw_fd(fd) }) }
}

struct Ways {
    kind: Kind,
    chip: Option<Chip>,
}

/// The first way of making a video that really works here, and the buffers for it.
fn find_way(screen: &mut Screen, asked: &Asked, wanted: Wanted) -> Result<(Ways, Pool), String> {
    let chip = screen.state.limits.device.filter(|_| !screen.state.limits.modifiers.is_empty()).and_then(Chip::of);
    if asked.encoding == Encoding::Any {
        let why = match &chip {
            None => "Spatil named no graphics chip".to_string(),
            Some(chip) if chip.nvidia => {
                let pool = screen.in_memory()?;
                match video::works(Kind::Nvidia, None, &pool.picture(0), wanted) {
                    Ok(()) => return Ok((Ways { kind: Kind::Nvidia, chip: None }, pool)),
                    Err(err) => err.to_string(),
                }
            }
            Some(chip) => {
                let tried = screen.on_chip(chip).and_then(|pool| {
                    video::works(Kind::Graphics, Some(&chip.node), &pool.picture(0), wanted).map_err(|err| err.to_string())?;
                    Ok(pool)
                });
                match tried {
                    Ok(pool) => return Ok((Ways { kind: Kind::Graphics, chip: Some(chip.clone()) }, pool)),
                    Err(err) => err,
                }
            }
        };
        eprintln!("spatil-record: no encoder on the graphics chip: {why}");
        note("processor", "Your graphics chip can't make videos here, so the processor does it. That is slower and uses more power.");
    }
    let pool = screen.in_memory()?;
    let wanted = Wanted { fps: asked.fps_processor, ..wanted };
    video::works(Kind::Processor, None, &pool.picture(0), wanted).map_err(|err| format!("no way to make a video: {err}"))?;
    Ok((Ways { kind: Kind::Processor, chip: None }, pool))
}

fn record(asked: &Asked) -> Result<(), String> {
    let text = |err: std::io::Error| err.to_string();
    let stop = stop_signals().map_err(text)?;
    // SAFETY: no arguments but flags.
    let bell = Arc::new(owned(unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) }).map_err(text)?);
    let mut screen = Screen::connect()?;
    screen.watch(&asked.target, asked.cursor)?;
    let wanted = Wanted { part: asked.part, fps: asked.fps, quality: asked.quality };
    let (ways, pool) = find_way(&mut screen, asked, wanted)?;
    let fps = if ways.kind == Kind::Processor { asked.fps_processor } else { asked.fps };
    let node = ways.chip.as_ref().map(|chip| chip.node.as_path());
    let encoder = Encoder::open(ways.kind, node, pool.size, Wanted { fps, ..wanted }).map_err(|err| err.to_string())?;

    let (work, works) = channel();
    let (news, newses) = channel();
    let mut sounds = asked.sounds.clone();
    if !sounds.is_empty()
        && let Err(err) = sound::listen(sounds.clone(), work.clone())
    {
        eprintln!("spatil-record: no sound: {err}");
        note("sound", "The sound server didn't answer, so this recording has no sound.");
        sounds.clear();
    }
    let worker = Worker { work, works: Some(works), news, bell: bell.clone(), encoder: Some(encoder) };
    let mut run = Run { asked, screen, ways, pool: Arc::new(pool), fps, sounds, worker, waiting: None, told: 1, last: None, pace: Pace::new(fps), orders: asked.orders.then(Orders::default) };
    run.go(&stop, &bell, &newses)
}

/// What the recording thread is made of, once there is a first picture.
struct Worker {
    work: Sender<Work>,
    works: Option<Receiver<Work>>,
    news: Sender<News>,
    bell: Arc<OwnedFd>,
    encoder: Option<Encoder>,
}

struct Run<'a> {
    asked: &'a Asked,
    screen: Screen,
    ways: Ways,
    pool: Arc<Pool>,
    fps: u32,
    sounds: Vec<sound::Source>,
    worker: Worker,
    /// The picture Spatil is drawing.
    waiting: Option<usize>,
    /// The limits `pool` was made for.
    told: u32,
    /// When the last picture was drawn or written again.
    last: Option<i64>,
    pace: Pace,
    /// None: nobody gives any, or no longer.
    orders: Option<Orders>,
}

/// Stdin, of which a line may come in parts.
#[derive(Default)]
struct Orders(Vec<u8>);

impl Orders {
    /// What came, once poll says that something did. None: whoever gave them is gone.
    fn read(&mut self) -> Option<Vec<Order>> {
        let mut bytes = [0u8; 256];
        // SAFETY: as many bytes as there is room for.
        let came = unsafe { libc::read(0, bytes.as_mut_ptr().cast(), bytes.len()) };
        if came <= 0 {
            return None;
        }
        self.0.extend(&bytes[..came as usize]);
        let whole = self.0.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
        let lines: Vec<u8> = self.0.drain(..whole).collect();
        Some(String::from_utf8_lossy(&lines).lines().filter_map(asked::order).collect())
    }
}

/// Why it ends, in a word for the program and a sentence for a person.
type Why = (&'static str, String);

impl Run<'_> {
    fn go(&mut self, stop: &OwnedFd, bell: &OwnedFd, newses: &Receiver<News>) -> Result<(), String> {
        let mut looked = 0;
        let mut why: Option<Why> = None;
        loop {
            if why.is_none() {
                why = self.next_picture()?;
            }
            if why.is_none() && now() - looked > LOOK_AT_DISK_NS {
                looked = now();
                if room(&self.asked.file).is_some_and(|left| left < ROOM_LEFT) {
                    why = Some(("disk", "The disk is almost full.".into()));
                }
            }
            if let Some((what, _)) = &why {
                if self.last.is_none() {
                    return Err(format!("it ended before the first picture ({what})"));
                }
                let _ = self.worker.work.send(Work::Stop { at: now() });
                break;
            }
            why = self.wait(stop, bell)?;
            while let Ok(news) = newses.try_recv() {
                match news {
                    News::Free => {}
                    News::SoundLost(index) => self.sound_lost(index),
                    News::Silent(index) => self.sound_missing(index),
                    News::SoundBack(index) => self.sound_back(index),
                    News::Ended(err) => return self.ended(why, err),
                }
            }
        }
        loop {
            match newses.recv() {
                Ok(News::Ended(err)) => return self.ended(why, err),
                Ok(_) => {}
                Err(_) => return Err("the recording thread ended by itself".into()),
            }
        }
    }

    fn ended(&self, why: Option<Why>, err: Option<av::Error>) -> Result<(), String> {
        let (what, text) = match (err, why) {
            (Some(err), _) if err.disk_full() => ("disk", "The disk is full.".into()),
            (Some(err), _) => ("error", err.to_string()),
            (None, Some(why)) => why,
            (None, None) => ("error", "nobody knows why".into()),
        };
        say(json!({ "what": "ended", "why": what, "text": text, "file": self.asked.file }));
        if what == "error" { leave(true) }
        Ok(())
    }

    fn sound_lost(&self, index: Option<usize>) {
        let (about, text) = match index.and_then(|index| self.sounds.get(index)) {
            Some(sound::Source::Microphone) => ("microphone", "The microphone stopped. The recording goes on without it."),
            Some(sound::Source::Computer) => ("computer", "The computer's sound stopped. The recording goes on without it."),
            None => ("sound", "The sound server stopped. The recording goes on without sound."),
        };
        note(about, text);
    }

    fn sound_missing(&self, index: usize) {
        let (about, text) = match self.sounds[index] {
            sound::Source::Microphone => ("microphone", "No microphone was found, so your voice isn't in this recording."),
            sound::Source::Computer => ("computer", "The computer's sound wasn't found, so it isn't in this recording."),
        };
        note(about, text);
    }

    fn sound_back(&self, index: usize) {
        let (about, text) = match self.sounds[index] {
            sound::Source::Microphone => ("microphone", "Your microphone is there now, and it is in the recording."),
            sound::Source::Computer => ("computer", "The computer's sound is there now, and it is in the recording."),
        };
        say(json!({ "what": "heard", "about": about, "text": text }));
    }

    /// Takes the picture that is ready and asks for the next one when it is time.
    fn next_picture(&mut self) -> Result<Option<Why>, String> {
        if self.screen.state.gone {
            return Ok(Some(("gone", "What was recorded has closed.".into())));
        }
        if let Some(index) = self.waiting
            && let Some(drawn) = self.screen.state.drawn.take()
        {
            self.waiting = None;
            match drawn {
                Drawn::Ready(at) => self.drawn(index, at)?,
                Drawn::WrongBuffer | Drawn::Failed => self.pool.give_back(index),
            }
        }
        if self.waiting.is_none() && self.told != self.screen.state.told {
            self.told = self.screen.state.told;
            if self.screen.state.limits.size != self.pool.size {
                self.pool = Arc::new(match &self.ways.chip {
                    Some(chip) => self.screen.on_chip(chip)?,
                    None => self.screen.in_memory()?,
                });
            }
        }
        if self.waiting.is_none()
            && now() >= self.pace.ask_at(self.screen.hz(&self.asked.target))
            && let Some(index) = self.pool.take()
        {
            let buffer = self.pool.buffers[index].clone();
            self.screen.ask(&buffer);
            self.waiting = Some(index);
        }
        if let Some(last) = self.last
            && now() - last >= STILL_NS
        {
            self.last = Some(now());
            let _ = self.worker.work.send(Work::Still { at: now() });
        }
        Ok(None)
    }

    fn drawn(&mut self, index: usize, at: i64) -> Result<(), String> {
        if let (Some(encoder), Some(works)) = (self.worker.encoder.take(), self.worker.works.take()) {
            let kind = encoder.kind();
            let (width, height) = encoder.size();
            let recorder = Recorder::new(&self.asked.file, encoder, self.sounds.len(), at).map_err(|err| err.to_string())?;
            let (news, bell) = (self.worker.news.clone(), self.worker.bell.clone());
            let tell = move |told: News| {
                let _ = news.send(told);
                ring(&bell);
            };
            let thread = std::thread::Builder::new().name("video".into());
            thread.spawn(move || recorder.run(&works, &tell)).map_err(|err| err.to_string())?;
            let encoder = match kind {
                Kind::Processor => "processor",
                Kind::Graphics | Kind::Nvidia => "graphics",
            };
            say(json!({ "what": "started", "file": self.asked.file, "encoder": encoder, "width": width, "height": height, "fps": self.fps }));
        }
        self.pace.came(at);
        self.last = Some(now());
        let _ = self.worker.work.send(Work::Picture { pool: self.pool.clone(), index, at });
        Ok(())
    }

    /// Until Spatil, the recording thread or a signal says something, or it is time to ask again.
    fn wait(&mut self, stop: &OwnedFd, bell: &OwnedFd) -> Result<Option<Why>, String> {
        let crashed = |err: &dyn std::fmt::Display| {
            eprintln!("spatil-record: the connection to Spatil: {err}");
            Some(("spatil", "Spatil has ended.".to_string()))
        };
        if let Err(err) = self.screen.queue.dispatch_pending(&mut self.screen.state) {
            return Ok(crashed(&err));
        }
        if let Err(err) = self.screen.queue.flush() {
            return Ok(crashed(&err));
        }
        let Some(guard) = self.screen.queue.prepare_read() else { return Ok(None) };
        let until = if self.waiting.is_some() { STILL_NS / 5 } else { (self.pace.ask_at(self.screen.hz(&self.asked.target)) - now()).clamp(1_000_000, STILL_NS / 5) };
        let until = if self.screen.state.drawn.is_some() { 0 } else { until };
        let time = libc::timespec { tv_sec: 0, tv_nsec: until };
        let fd = |fd: i32| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut fds = [fd(guard.connection_fd().as_fd().as_raw_fd()), fd(stop.as_raw_fd()), fd(bell.as_raw_fd()), fd(if self.orders.is_some() { 0 } else { -1 })];
        // SAFETY: the array and the time live through the call.
        unsafe { libc::ppoll(fds.as_mut_ptr(), fds.len() as u64, &time, std::ptr::null()) };
        if fds[2].revents != 0 {
            let mut count = 0u64;
            // SAFETY: eight bytes into eight bytes.
            unsafe { libc::read(bell.as_raw_fd(), (&raw mut count).cast(), 8) };
        }
        if fds[0].revents != 0
            && let Err(err) = guard.read()
            && !matches!(&err, WaylandError::Io(err) if err.kind() == std::io::ErrorKind::WouldBlock)
        {
            return Ok(crashed(&err));
        }
        if let Err(err) = self.screen.queue.dispatch_pending(&mut self.screen.state) {
            return Ok(crashed(&err));
        }
        let stop = fds[3].revents != 0 && self.obey();
        Ok((stop || fds[1].revents != 0).then(|| ("asked", String::new())))
    }

    /// Whether to stop.
    fn obey(&mut self) -> bool {
        let Some(orders) = self.orders.as_mut().and_then(Orders::read) else {
            self.orders = None;
            return false;
        };
        for order in &orders {
            let _ = match *order {
                Order::Quiet(at) => self.worker.work.send(Work::Quiet { at }),
                Order::Aloud(at) => self.worker.work.send(Work::Aloud { at }),
                Order::Stop => Ok(()),
            };
        }
        orders.contains(&Order::Stop)
    }
}

fn ring(bell: &OwnedFd) {
    let one = 1u64;
    // SAFETY: eight bytes from eight bytes.
    unsafe { libc::write(bell.as_raw_fd(), (&raw const one).cast(), 8) };
}

/// Bytes free where the file is.
fn room(file: &std::path::Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let folder = std::path::absolute(file).ok()?;
    let folder = std::ffi::CString::new(folder.parent()?.as_os_str().as_bytes()).ok()?;
    // SAFETY: the name ends with a zero, and the struct is filled in when the call says so.
    unsafe {
        let mut about: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(folder.as_ptr(), &mut about) == 0).then(|| about.f_bavail * about.f_frsize)
    }
}
