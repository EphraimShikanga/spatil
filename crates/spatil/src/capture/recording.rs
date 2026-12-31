//! Recordings: one `spatil-record` at a time, what it says, and what people hear of it.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, Mode, PostAction};
use smithay::reexports::wayland_server::backend::ObjectId;
use spatil_config::{Quality, SessionState};
use spatil_shell::recording::Running;
use spatil_shell::sample::{CaptureTarget, Sound};

use super::choosing::{Purpose, Wanted};
use super::{home, stamp_now, unique_path, user_dirs};
use crate::children::ChildId;
use crate::scene::components::WaylandSurface;
use crate::redraw::Next;
use crate::state::SpatilState;

const RECORDER: &str = "spatil-record";
/// Finishing a file takes far less, and one that is killed still plays.
const FINISHES_WITHIN: Duration = Duration::from_secs(10);
/// PipeWire may name a recorder's microphone this long after it ended.
const LINGERS: Duration = Duration::from_secs(2);
const SECOND: Duration = Duration::from_secs(1);

/// What is recorded.
#[derive(Debug, Clone, PartialEq)]
pub enum Of {
    Screen(String),
    /// `[x, y, w, h]` in the screen's pixels.
    Area { output: String, piece: [u32; 4] },
    Window(ObjectId),
}

impl Of {
    fn target(&self) -> CaptureTarget {
        match self {
            Self::Screen(_) => CaptureTarget::View,
            Self::Area { .. } => CaptureTarget::Area,
            Self::Window(_) => CaptureTarget::Window,
        }
    }
}

/// A recording to start.
#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    pub of: Of,
    pub cursor: bool,
    pub sound: Sound,
    pub by_key: bool,
}

pub struct Recording {
    /// Which one: a line of the last is nobody's.
    number: u64,
    child: Option<ChildId>,
    pid: u32,
    orders: ChildStdin,
    of: Of,
    /// What is heard now, and what was to be.
    sound: Sound,
    wanted: Sound,
    by_key: bool,
    file: PathBuf,
    /// Its first picture is there.
    began: Option<Instant>,
    stopping: Option<Instant>,
    /// For the notice at its end.
    remark: Option<&'static str>,
}

#[derive(Default)]
pub struct Recordings {
    pub(super) now: Option<Recording>,
    count: u64,
    /// The process of the last one, and when it was over.
    last: Option<(u32, Instant)>,
}

/// A line the recorder says.
#[derive(Debug, Clone, PartialEq)]
enum Said {
    Started { by_processor: bool },
    Note { about: String, text: String },
    /// A sound that was away.
    Heard { about: String, text: String },
    /// Why, in a word for us and a sentence for a person.
    Ended { why: String, text: String },
    Failed(String),
}

fn read_line(line: &str) -> Option<Said> {
    let line: serde_json::Value = serde_json::from_str(line).ok()?;
    let word = |key: &str| line[key].as_str().unwrap_or_default().to_string();
    match line["what"].as_str()? {
        "started" => Some(Said::Started { by_processor: line["encoder"] == "processor" }),
        "note" => Some(Said::Note { about: word("about"), text: word("text") }),
        "heard" => Some(Said::Heard { about: word("about"), text: word("text") }),
        "ended" => Some(Said::Ended { why: word("why"), text: word("text") }),
        "failed" => Some(Said::Failed(word("why"))),
        _ => None,
    }
}

/// The whole lines in `told`, which keeps what comes after them.
fn whole_lines(told: &mut Vec<u8>) -> Vec<String> {
    let end = told.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
    let lines: Vec<u8> = told.drain(..end).collect();
    String::from_utf8_lossy(&lines).lines().map(str::to_string).collect()
}

/// 16 is the sharpest and largest that means anything, 34 the smallest.
fn number_for(quality: Quality) -> u8 {
    match quality {
        Quality::Small => 30,
        Quality::Normal => 24,
        Quality::Sharp => 18,
    }
}

/// The recorder's words for `take`; None: the window is gone. `window` is its id for other programs.
fn arguments(take: &Take, window: Option<String>, config: &spatil_config::Recording, file: &Path) -> Option<Vec<OsString>> {
    let (config, _) = config.checked();
    let mut out: Vec<OsString> = vec!["--orders".into(), "--file".into(), file.into()];
    let mut say = |name: &str, value: String| out.extend([name.into(), value.into()]);
    match &take.of {
        Of::Screen(name) => say("--screen", name.clone()),
        Of::Area { output, piece: [x, y, w, h] } => {
            say("--screen", output.clone());
            say("--area", format!("{x},{y},{w}x{h}"));
        }
        Of::Window(_) => say("--window", window?),
    }
    say("--fps", config.fps.to_string());
    say("--fps-processor", config.fps_processor.to_string());
    say("--quality", number_for(config.quality_mode().0).to_string());
    let sounds = [(take.sound.computer(), "computer"), (take.sound.microphone(), "microphone")];
    let sounds: Vec<&str> = sounds.into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect();
    if !sounds.is_empty() {
        say("--sound", sounds.join(","));
    }
    if take.cursor {
        out.push("--cursor".into());
    }
    Some(out)
}

/// The notice at its end: what happened, and what else there is to say before where the file is.
fn farewell(why: &str, text: &str, of: &Of) -> (&'static str, String) {
    match (why, of) {
        ("asked", _) => ("Recording saved", String::new()),
        ("gone", Of::Window(_)) => ("The recording is over", "The window was closed. ".into()),
        ("gone", _) => ("The recording is over", "The screen was unplugged. ".into()),
        _ => ("The recording stopped by itself", format!("{text} ")),
    }
}

/// What was to be heard and isn't.
fn missing(wanted: Sound, heard: Sound) -> Option<&'static str> {
    let microphone = wanted.microphone() && !heard.microphone();
    let computer = wanted.computer() && !heard.computer();
    match (microphone, computer) {
        (false, false) => None,
        _ if heard == Sound::None => Some("It has no sound"),
        (true, _) => Some("Your microphone isn't in it"),
        (false, true) => Some("Only your microphone is in it"),
    }
}

fn videos_dir(config: &spatil_config::Recording) -> PathBuf {
    config.videos_dir(std::env::var("XDG_VIDEOS_DIR").ok().as_deref(), user_dirs().as_deref(), &home())
}

fn monotonic_ns() -> i128 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: fills in the struct it is given.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
    i128::from(time.tv_sec) * 1_000_000_000 + i128::from(time.tv_nsec)
}

impl SpatilState {
    /// The key: stops the recording that runs or is about to, else starts one as the panel was last
    /// set, but at once.
    pub(crate) fn record_key(&mut self) {
        if self.capture.recordings.now.is_some() {
            return self.stop_recording();
        }
        if self.about_to_record() {
            return self.stop_choosing();
        }
        let set = self.shell.capture.video.clone();
        // Nobody finds out by a key they try that they were heard.
        let first = !SessionState::load().capture.recording.by_key;
        let sound = if first { set.sound.without_microphone() } else { set.sound };
        let purpose = Purpose::Record { sound, by_key: true };
        if set.target != CaptureTarget::Window {
            // It would wait for the card to go, and nobody would know why.
            self.shell_do(|f| f.close_orb());
            return self.want_picture(Wanted { target: set.target, delay: Duration::ZERO, cursor: set.cursor, purpose });
        }
        let window = self.focused_entity().and_then(|window| self.world.get::<&WaylandSurface>(window).ok().map(|w| w.id.clone()));
        match window {
            Some(id) => self.start_recording(Take { of: Of::Window(id), cursor: set.cursor, sound, by_key: true }),
            None => self.shell.show_hint("No window is in use"),
        }
    }

    pub(super) fn recording_failed(&mut self, why: &str) {
        tracing::warn!("recording: {why}");
        self.post_own_notice("The recording didn't start", why, None);
        self.tell_recording(serde_json::json!({ "state": "failed", "error": why }));
    }

    fn tell_recording(&mut self, data: serde_json::Value) {
        self.broadcast_event(&spatil_ipc::SpatilEvent::with_data("recording", data));
    }

    pub(super) fn start_recording(&mut self, take: Take) {
        if self.capture.recordings.now.is_some() {
            return;
        }
        match self.may_capture().and_then(|()| self.run_recorder(take)) {
            Ok(recording) => {
                tracing::info!("recording {:?} to {}", recording.of, recording.file.display());
                self.capture.recordings.now = Some(recording);
                self.show_recording();
                self.sync_privacy();
                self.hold_a_banner();
            }
            Err(why) => self.recording_failed(&why),
        }
    }

    fn run_recorder(&mut self, take: Take) -> Result<Recording, String> {
        let window = match &take.of {
            Of::Window(id) => self.foreign_toplevels.get(id).map(|handle| handle.identifier()),
            _ => None,
        };
        let folder = videos_dir(&self.config.recording);
        std::fs::create_dir_all(&folder).map_err(|err| format!("{}: {err}", folder.display()))?;
        let file = unique_path(&folder, &format!("spatil-{}", stamp_now()), ".mp4", |path| path.exists());
        let arguments = arguments(&take, window, &self.config.recording, &file).ok_or("the window is gone")?;

        let beside = std::env::current_exe().ok().and_then(|own| Some(own.parent()?.join(RECORDER)));
        let mut command = Command::new(beside.filter(|path| path.exists()).unwrap_or_else(|| RECORDER.into()));
        crate::shell::launch::apply_child_env(&mut command);
        crate::children::own_group(&mut command).args(arguments).stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = crate::shell::launch::start(&mut command).map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => format!("The program that records, {RECORDER}, isn't installed."),
            _ => format!("{RECORDER}: {err}"),
        })?;
        let (Some(orders), Some(said)) = (child.stdin.take(), child.stdout.take()) else { return Err("no way to talk to the recorder".into()) };

        self.capture.recordings.count += 1;
        let number = self.capture.recordings.count;
        let id = self.children.track(&child, RECORDER);
        let mut told = Vec::new();
        let source = Generic::new(said, Interest::READ, Mode::Level);
        let hear = self.loop_handle.insert_source(source, move |_, said, state: &mut SpatilState| {
            state.wake("a recording");
            let mut bytes = [0u8; 1024];
            // SAFETY: read from, never closed or replaced.
            let came = unsafe { said.get_mut() }.read(&mut bytes).unwrap_or(0);
            told.extend(&bytes[..came]);
            for line in whole_lines(&mut told) {
                state.recorder_said(number, &line);
            }
            if came > 0 {
                return Ok(PostAction::Continue);
            }
            state.recorder_left(number);
            Ok(PostAction::Remove)
        });
        if let Err(err) = hear {
            if let Some(id) = id {
                self.children.kill(id);
            }
            return Err(format!("the recorder can't be heard: {err}"));
        }
        let wished = self.shell.capture.video.sound.microphone();
        let quieter = take.by_key && wished && !take.sound.microphone();
        if quieter {
            self.shell.show_hint("Recording without your microphone, as this key is new");
        }
        Ok(Recording {
            number,
            child: id,
            pid: child.id(),
            orders,
            of: take.of,
            sound: take.sound,
            wanted: take.sound,
            by_key: take.by_key,
            file,
            began: None,
            stopping: None,
            remark: quieter.then_some("Your microphone was off, because the key was new. From now on the key does what the panel says. "),
        })
    }

    /// From the panel, the orb's line, the drawer and the key.
    pub(crate) fn stop_recording(&mut self) {
        let Some(recording) = &mut self.capture.recordings.now else { return self.shell.show_hint("Nothing is recorded") };
        if recording.stopping.is_none() {
            // One that doesn't hear it has left, and is told of then.
            let _ = recording.orders.write_all(b"stop\n");
            recording.stopping = Some(Instant::now());
            self.show_recording();
        }
    }

    /// From this moment on nothing is heard, or again.
    pub(crate) fn recording_locked(&mut self, locked: bool) {
        if let Some(recording) = &mut self.capture.recordings.now {
            let order = format!("{} {}\n", if locked { "quiet" } else { "aloud" }, monotonic_ns());
            if let Err(err) = recording.orders.write_all(order.as_bytes())
                && locked
                && let Some(id) = recording.child
            {
                // Better no recording than one that listens to a locked room.
                tracing::warn!("recording: the recorder can't be told to be quiet: {err}");
                self.children.kill(id);
            }
        }
    }

    fn recorder_said(&mut self, number: u64, line: &str) {
        let Some(said) = read_line(line) else { return tracing::debug!("recorder: {line}") };
        let Some(recording) = self.capture.recordings.now.as_mut().filter(|recording| recording.number == number) else { return };
        match said {
            Said::Started { by_processor } => {
                recording.began = Some(Instant::now());
                let (by_key, file) = (recording.by_key, recording.file.display().to_string());
                self.shell.capture.video.by_processor = by_processor;
                self.remember_recording(|saved| (saved.by_key, saved.by_processor) = (saved.by_key || by_key, by_processor));
                self.tell_recording(serde_json::json!({ "state": "started", "path": file }));
            }
            Said::Note { about, text } => {
                recording.sound = match about.as_str() {
                    "processor" => return self.tell_of_processor(&text),
                    "microphone" => recording.sound.without_microphone(),
                    "computer" => recording.sound.without_computer(),
                    _ => Sound::None,
                };
                self.shell.show_hint(&text);
                self.post_own_notice("The recording has less sound", &text, None);
            }
            Said::Heard { about, text } => {
                recording.sound = match about.as_str() {
                    "microphone" => recording.sound.with_microphone(),
                    _ => recording.sound.with_computer(),
                };
                self.shell.show_hint(&text);
                self.post_own_notice("The recording has more sound", &text, None);
            }
            Said::Ended { why, text } => {
                let (title, before) = farewell(&why, &text, &recording.of);
                self.end_recording(title, &before);
            }
            Said::Failed(why) => {
                // Stopped before its first picture, there is nothing to tell.
                let asked = recording.stopping.is_some();
                self.forget_recording();
                if !asked {
                    self.recording_failed(&why);
                }
            }
        }
        self.show_recording();
    }

    fn tell_of_processor(&mut self, text: &str) {
        if !SessionState::load().capture.recording.told_processor {
            self.remember_recording(|saved| saved.told_processor = true);
            self.post_own_notice("Recording with the processor", text, None);
        }
    }

    fn remember_recording(&mut self, change: impl FnOnce(&mut spatil_config::RecordingState)) {
        let mut state = SessionState::load();
        change(&mut state.capture.recording);
        state.save();
    }

    /// Its last line should have come before.
    fn recorder_left(&mut self, number: u64) {
        let Some(recording) = self.capture.recordings.now.as_ref().filter(|recording| recording.number == number) else { return };
        if recording.began.is_some() {
            return self.end_recording("The recording stopped by itself", "The recorder crashed. What it had until then is saved. ");
        }
        let asked = recording.stopping.is_some();
        self.forget_recording();
        if !asked {
            self.recording_failed("The recorder ended by itself.");
        }
    }

    fn forget_recording(&mut self) -> Option<Recording> {
        let recording = self.capture.recordings.now.take()?;
        self.capture.recordings.last = Some((recording.pid, Instant::now()));
        self.show_recording();
        self.sync_privacy();
        Some(recording)
    }

    fn end_recording(&mut self, title: &str, before: &str) {
        let Some(recording) = self.forget_recording() else { return };
        let path = recording.file.display().to_string();
        tracing::info!("{title}: {before}{path}");
        let body = format!("{before}{}{path}", recording.remark.unwrap_or_default());
        self.post_own_notice(title, &body, Some(recording.file));
        self.tell_recording(serde_json::json!({ "state": "ended", "path": path, "title": title }));
    }

    /// Every frame: the time on the orb's line, and a recorder that doesn't come to its end.
    pub(crate) fn tick_recording(&mut self) -> Next {
        let Some(recording) = &self.capture.recordings.now else { return Next::Rest };
        let next = match (recording.stopping, recording.began) {
            (Some(since), _) => Next::At((since + FINISHES_WITHIN).max(Instant::now() + SECOND)),
            (None, Some(began)) => Next::At(began + SECOND * (began.elapsed().as_secs() as u32 + 1)),
            (None, None) => Next::Rest,
        };
        if recording.stopping.is_some_and(|since| since.elapsed() > FINISHES_WITHIN)
            && let Some(id) = recording.child
        {
            tracing::warn!("recording: the recorder didn't finish; ending it");
            self.children.kill(id);
        }
        self.show_recording();
        next
    }

    fn show_recording(&mut self) {
        let silenced = self.mic_muted();
        self.shell.recording = self.capture.recordings.now.as_ref().map(|recording| Running {
            target: recording.of.target(),
            microphone: recording.sound.microphone(),
            silenced,
            seconds: recording.began.map(|began| began.elapsed().as_secs()),
            saving: recording.stopping.is_some(),
            trouble: missing(recording.wanted, recording.sound).map(str::to_string),
        });
    }

    pub(crate) fn recording(&self) -> bool {
        self.capture.recordings.now.is_some()
    }

    /// A screen or a part of one, where messages would be in the picture.
    pub(super) fn records_a_screen(&self) -> bool {
        self.capture.recordings.now.as_ref().is_some_and(|recording| !matches!(recording.of, Of::Window(_)))
    }

    /// This process is our own recorder, which has a line of its own.
    pub(crate) fn is_recorder(&self, pid: u32) -> bool {
        let recordings = &self.capture.recordings;
        recordings.now.as_ref().is_some_and(|recording| recording.pid == pid)
            || recordings.last.is_some_and(|(last, at)| last == pid && at.elapsed() < LINGERS)
    }

    /// For tests.
    pub(super) fn recording_report(&self) -> serde_json::Value {
        let Some(recording) = &self.capture.recordings.now else { return serde_json::Value::Null };
        let shown = self.shell.recording.as_ref();
        serde_json::json!({
            "pid": recording.pid,
            "path": recording.file.display().to_string(),
            "target": recording.of.target().key(),
            "began": recording.began.is_some(),
            "microphone": recording.sound.microphone(),
            "says": shown.map(Running::says),
            "adds": shown.and_then(Running::adds),
        })
    }
}

#[cfg(test)]
#[path = "../tests/capture/recording.rs"]
mod tests;
