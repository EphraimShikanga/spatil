//! Screenshots and bug bundles: the next frame rendered offscreen, read back, written off the loop.

pub mod area;
pub mod choosing;
pub mod orders;
pub mod recording;
pub mod sessions;
pub mod sharing;
pub mod shots;
pub mod watchers;
pub mod window;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use smithay::reexports::calloop::channel::{Event, Sender, channel};
use spatil_hud::render::snapshot::{Readback, rgba_rows, write_png};

use crate::state::SpatilState;

/// A readback not mapped by then has failed.
const READBACK_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Screenshot,
    BugBundle,
}

impl Kind {
    pub fn command(self) -> &'static str {
        match self {
            Self::Screenshot => "screenshot",
            Self::BugBundle => "bug_bundle",
        }
    }

    fn saved(self, copied: bool) -> &'static str {
        match self {
            Self::Screenshot if copied => "Screenshot saved and copied",
            Self::Screenshot => "Screenshot saved",
            Self::BugBundle => "Bug bundle saved",
        }
    }
}

#[derive(Debug)]
pub struct Saved {
    pub path: PathBuf,
    /// A PNG for the clipboard.
    pub copy: Option<Vec<u8>>,
}

#[derive(Debug)]
pub struct Outcome {
    pub kind: Kind,
    pub result: Result<Saved, String>,
}

struct Target {
    texture: wgpu::Texture,
    readback: Readback,
}

type Mapped = Arc<Mutex<Option<Result<(), String>>>>;

struct InFlight {
    /// The outputs drawn, primary first.
    shots: Vec<(String, Mapped)>,
    started: Instant,
    stamp: String,
    scene: serde_json::Value,
}

#[derive(Default)]
pub struct Capture {
    /// Pictures for apps.
    pub orders: orders::Orders,
    /// Our own that wait for a frame.
    shots: Vec<shots::Shot>,
    bundle_wanted: bool,
    pub asking: choosing::Asking,
    pub(crate) sharing: sharing::Sharing,
    pub(crate) watchers: watchers::Watchers,
    pub(crate) recordings: recording::Recordings,
    in_flight: Option<InFlight>,
    /// One offscreen target per output name, kept between captures.
    targets: std::collections::HashMap<String, Target>,
    done: Option<Sender<Outcome>>,
}

impl Capture {
    /// An app's picture or one of our own needs a drawn frame.
    pub fn busy(&self) -> bool {
        self.orders.busy() || !self.shots.is_empty() || self.bundle_wanted || self.asking.waits_for_a_frame()
    }
}

/// Local time as `YYYY-MM-DD_HH-MM-SS`.
pub fn stamp_now() -> String {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r writes only into `tm`, which outlives the call.
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return format!("unix-{now}");
    }
    stamp(tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

pub fn stamp(year: i32, month: i32, day: i32, hour: i32, minute: i32, second: i32) -> String {
    format!("{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}")
}

pub fn expired(deadline_ms: u64, now_ms: u64) -> bool {
    now_ms > deadline_ms
}

/// A capture's `text`: a number is the deadline, a word the output.
pub fn capture_args(text: &str) -> (Option<u64>, Option<String>) {
    let mut deadline = None;
    let mut output = None;
    for word in text.split_whitespace() {
        match word.parse::<u64>() {
            Ok(ms) => deadline = Some(ms),
            Err(_) => output = Some(word.to_string()),
        }
    }
    (deadline, output)
}

/// Where pictures go, by the config, the environment and the system's own list of folders.
pub fn pictures_dir(config: &spatil_config::Capture) -> PathBuf {
    config.pictures_dir(std::env::var("XDG_PICTURES_DIR").ok().as_deref(), user_dirs().as_deref(), &home())
}

/// The system's own list of folders.
fn user_dirs() -> Option<String> {
    let folder = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home().join(".config"), PathBuf::from);
    std::fs::read_to_string(folder.join("user-dirs.dirs")).ok()
}

/// `$SPATIL_BUGS_DIR`, else `$XDG_STATE_HOME/spatil/bugs`, else `~/.local/state/spatil/bugs`.
pub fn bugs_dir(chosen: Option<&str>, state: Option<&str>, home: &Path) -> PathBuf {
    if let Some(dir) = chosen.filter(|p| !p.is_empty()) {
        return PathBuf::from(dir);
    }
    match state.filter(|p| !p.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("spatil/bugs"),
        None => home.join(".local/state/spatil/bugs"),
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// `base` + `suffix` in `dir`, or `base-2`, `base-3`… when that name is taken.
pub fn unique_path(dir: &Path, base: &str, suffix: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let first = dir.join(format!("{base}{suffix}"));
    if !taken(&first) {
        return first;
    }
    (2..).map(|n| dir.join(format!("{base}-{n}{suffix}"))).find(|p| !taken(p)).unwrap()
}

/// A new file called `base` + `suffix` in `dir`, or as `unique_path` counts on.
fn create_unique(dir: &Path, base: &str, suffix: &str) -> Result<(std::fs::File, PathBuf), String> {
    loop {
        let path = unique_path(dir, base, suffix, |p| p.exists());
        match std::fs::File::create_new(&path) {
            Ok(file) => return Ok((file, path)),
            // Another picture of the same second was faster.
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(format!("{}: {err}", path.display())),
        }
    }
}

/// Points `<dir>/latest` at `target` (a name inside `dir`), replacing any old link in one rename.
fn point_latest(dir: &Path, target: &Path) -> Result<(), String> {
    let name = target.file_name().ok_or("bundle has no name")?;
    let tmp = dir.join(format!(".latest-{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    std::os::unix::fs::symlink(name, &tmp).map_err(|e| format!("latest link: {e}"))?;
    std::fs::rename(&tmp, dir.join("latest")).map_err(|e| format!("latest link: {e}"))
}

/// One output's frame, read back.
pub struct Frame {
    pub output: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// `frame.png` (the first frame: the primary), `frame-<output>.png` for each, `scene.json`
/// and `log.txt` in a new folder, which `latest` then points at.
pub fn write_bundle(bugs: &Path, stamp: &str, frames: &[Frame], scene: &serde_json::Value, log: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(bugs).map_err(|e| format!("{}: {e}", bugs.display()))?;
    let dir = unique_path(bugs, stamp, "", |p| p.exists());
    std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let primary = frames.first().ok_or("no frame to save")?;
    write_png(&dir.join("frame.png"), primary.width, primary.height, &primary.rgba)?;
    for frame in frames {
        write_png(&dir.join(format!("frame-{}.png", frame.output)), frame.width, frame.height, &frame.rgba)?;
    }
    let json = serde_json::to_string_pretty(scene).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("scene.json"), json + "\n").map_err(|e| format!("scene.json: {e}"))?;
    std::fs::write(dir.join("log.txt"), log).map_err(|e| format!("log.txt: {e}"))?;
    point_latest(bugs, &dir)?;
    Ok(dir)
}

struct Padded {
    output: String,
    padded: Vec<u8>,
    width: u32,
    height: u32,
    padded_row: u32,
    format: wgpu::TextureFormat,
}

struct Job {
    frames: Vec<Padded>,
    stamp: String,
    scene: serde_json::Value,
}

impl Job {
    fn run(self) -> Result<Saved, String> {
        let frames: Result<Vec<Frame>, String> = self
            .frames
            .into_iter()
            .map(|f| {
                let rgba = rgba_rows(&f.padded, f.width, f.padded_row, f.format)?;
                Ok(Frame { output: f.output, width: f.width, height: f.height, rgba })
            })
            .collect();
        let bugs = bugs_dir(
            std::env::var("SPATIL_BUGS_DIR").ok().as_deref(),
            std::env::var("XDG_STATE_HOME").ok().as_deref(),
            &home(),
        );
        let path = write_bundle(&bugs, &self.stamp, &frames?, &self.scene, &crate::log_ring::contents())?;
        Ok(Saved { path, copy: None })
    }
}

impl SpatilState {
    /// Nothing is captured while locked or off screen.
    fn may_capture(&self) -> Result<(), String> {
        if self.session_locked() {
            return Err("the session is locked".into());
        }
        if !self.backend.active() {
            return Err("the output is not active (VT switched away)".into());
        }
        Ok(())
    }

    /// Asks for a bundle of every output, with the next frame.
    pub fn request_bundle(&mut self) {
        self.wake("a picture is wanted");
        match self.may_capture() {
            Ok(()) => self.capture.bundle_wanted = true,
            Err(why) => self.capture_finished(Outcome { kind: Kind::BugBundle, result: Err(why) }),
        }
    }

    /// Runs `work` on a thread; what comes of it is told on the loop.
    fn off_the_loop(&mut self, kind: Kind, work: impl FnOnce() -> Result<Saved, String> + Send + 'static) {
        let done = self.capture.done.clone().map_or_else(|| self.outcomes(), Ok);
        let started = done.and_then(|done| {
            let work = move || _ = done.send(Outcome { kind, result: work() });
            let thread = std::thread::Builder::new().name("spatil-capture".into());
            thread.spawn(work).map(drop).map_err(|err| format!("cannot start the writer thread: {err}"))
        });
        if let Err(why) = started {
            self.capture_finished(Outcome { kind, result: Err(why) });
        }
    }

    fn outcomes(&mut self) -> Result<Sender<Outcome>, String> {
        let (tx, rx) = channel::<Outcome>();
        self.loop_handle
            .insert_source(rx, |event, _, state: &mut SpatilState| {
                if let Event::Msg(outcome) = event {
                    state.capture_finished(outcome);
                }
            })
            .map_err(|err| format!("no capture channel: {err}"))?;
        self.capture.done = Some(tx.clone());
        Ok(tx)
    }

    /// IPC: `text` may hold a deadline in Unix milliseconds and an output's name, in any
    /// order. A request read after its deadline is dropped, because a host script that gave
    /// up waiting has made its own bundle by then.
    pub fn ipc_capture(&mut self, kind: Kind, text: Option<&str>) {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let (deadline, output) = capture_args(text.unwrap_or(""));
        if let Some(deadline) = deadline
            && expired(deadline, now_ms)
        {
            tracing::info!("dropping a {} request that arrived {} ms after its deadline", kind.command(), now_ms - deadline);
            return;
        }
        if kind == Kind::BugBundle {
            return self.request_bundle();
        }
        let named = output.is_some();
        let output = match output {
            Some(name) if self.outputs.by_name(&name).is_none() => return self.shot_failed(format!("no output called {name}")),
            Some(name) => name,
            None => self.outputs.primary().map(|slot| slot.name().to_string()).unwrap_or_default(),
        };
        self.take_shot(shots::Shot { of: shots::Of::Everything { output, named }, cursor: true, copy: false });
    }

    /// After an output's frame: draws what waits, offscreen, now. For a bundle that is every output:
    /// drawing changes no state, so they show the same moment. True: it did.
    pub fn render_capture(&mut self) -> bool {
        let shot = self.freeze_a_screen() | self.draw_offers() | self.serve_shots();
        if !self.capture.bundle_wanted || self.capture.in_flight.is_some() {
            return shot;
        }
        self.capture.bundle_wanted = false;
        let names: Vec<String> = self.outputs.iter().map(|slot| slot.name().to_string()).collect();
        let mut shots = Vec::new();
        for name in names {
            match self.capture_output(&name) {
                Some(mapped) => shots.push((name, mapped)),
                None => tracing::warn!("capture: {name} has no frame to draw"),
            }
        }
        let scene = self.bundle_report();
        self.capture.in_flight = Some(InFlight { shots, started: Instant::now(), stamp: stamp_now(), scene });
        self.watch_flights();
        true
    }

    /// Draws one output into its offscreen target and starts its readback.
    fn capture_output(&mut self, name: &str) -> Option<Mapped> {
        let index = self.outputs.index_of(name)?;
        let (width, height) = self.outputs.get(index)?.render_size;
        let gpu = &mut self.wgpu_state;
        let format = gpu.format;
        let fits = self.capture.targets.get(name).is_some_and(|t| {
            t.readback.width == width && t.readback.height == height && t.readback.format == format
        });
        if !fits {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("capture target"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let readback = Readback::new(&gpu.device, width, height, format);
            self.capture.targets.insert(name.to_string(), Target { texture, readback });
        }
        let view = self.capture.targets[name].texture.create_view(&wgpu::TextureViewDescriptor::default());

        self.draw_whole(index, &view);
        let gpu = &self.wgpu_state;
        let target = &self.capture.targets[name];

        let mut encoder =
            gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("capture copy") });
        target.readback.copy_from(&mut encoder, &target.texture);
        gpu.queue.submit(std::iter::once(encoder.finish()));
        let mapped: Mapped = Arc::new(Mutex::new(None));
        let slot = mapped.clone();
        target.readback.map(move |result| {
            if let Ok(mut slot) = slot.lock() {
                *slot = Some(result.map_err(|e| e.to_string()));
            }
        });
        Some(mapped)
    }

    /// Every frame: hands the mapped readbacks to a writer thread, without waiting on the GPU.
    pub fn poll_capture(&mut self) {
        self.deliver_pictures();
        let Some(flight) = self.capture.in_flight.as_ref() else { return };
        let _ = self.wgpu_state.device.poll(wgpu::PollType::Poll);
        let states: Vec<Option<Result<(), String>>> =
            flight.shots.iter().map(|(_, m)| m.lock().ok().and_then(|m| m.clone())).collect();
        let all_mapped = states.iter().all(Option::is_some);
        let timed_out = !all_mapped && flight.started.elapsed() > READBACK_TIMEOUT;
        if !all_mapped && !timed_out {
            return;
        }
        let flight = self.capture.in_flight.take().unwrap();
        let fail = |state: &mut Self, why: String| state.capture_finished(Outcome { kind: Kind::BugBundle, result: Err(why) });
        if flight.shots.is_empty() {
            return fail(self, "no output to capture".into());
        }
        let mut frames = Vec::new();
        for ((name, _), mapped) in flight.shots.iter().zip(states) {
            let why = match mapped {
                Some(Ok(())) => None,
                Some(Err(why)) => Some(format!("GPU readback failed: {why}")),
                // Dropped with its map still pending; the next capture makes a fresh one.
                None => Some(format!("GPU readback not ready after {READBACK_TIMEOUT:?}")),
            };
            if let Some(why) = why {
                self.capture.targets.remove(name);
                return fail(self, why);
            }
            let readback = &self.capture.targets[name].readback;
            let padded = match readback.take_padded() {
                Ok(padded) => padded,
                Err(why) => return fail(self, why),
            };
            frames.push(Padded {
                output: name.clone(),
                padded,
                width: readback.width,
                height: readback.height,
                padded_row: readback.padded_row,
                format: readback.format,
            });
        }
        let job = Job { frames, stamp: flight.stamp, scene: flight.scene };
        self.off_the_loop(Kind::BugBundle, move || job.run());
    }

    fn capture_finished(&mut self, outcome: Outcome) {
        self.wake("a picture is done");
        let kind = outcome.kind;
        let data = match outcome.result {
            Ok(Saved { path, copy }) => {
                let said = kind.saved(copy.is_some());
                if let Some(png) = copy {
                    self.copy_picture(png);
                }
                tracing::info!("{said}: {}", path.display());
                self.post_own_notice(said, &path.display().to_string(), (kind == Kind::Screenshot).then(|| path.clone()));
                serde_json::json!({ "path": path.display().to_string() })
            }
            Err(why) => {
                tracing::warn!("{} failed: {why}", kind.command());
                self.post_own_notice("Capture failed", &why, None);
                serde_json::json!({ "error": why })
            }
        };
        self.broadcast_event(&spatil_ipc::SpatilEvent::with_data(kind.command(), data));
    }

    /// What a bug bundle's scene.json holds.
    pub fn bundle_report(&self) -> serde_json::Value {
        let backend = if crate::backend::real_session() { "drm" } else { "nested" };
        serde_json::json!({
            "scene": self.scene_report(),
            "orb": self.orb_report(),
            "input_devices": self.input_devices_report(),
            "borrowed": self.borrowed_report(),
            "switch": self.switch_report(),
            "gesture": self.gesture_report(),
            "touch": self.touch_report(),
            "level": self.shell.level_report(),
            "build": { "commit": env!("SPATIL_GIT_COMMIT"), "version": env!("CARGO_PKG_VERSION") },
            "backend": backend,
            "output": self.outputs.primary().map(|o| o.info.report()),
            "outputs": self.outputs_report(),
            "adapter": self.wgpu_state.adapter_name,
            "config_path": spatil_config::SpatilConfig::config_path(),
        })
    }
}

#[cfg(test)]
#[path = "tests/capture.rs"]
mod tests;
