//! Screenshots and bug bundles: the next frame rendered offscreen, read back, written off the loop.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use smithay::reexports::calloop::channel::{Event, Sender, channel};

use crate::hud::render::snapshot::{Readback, rgba_rows, write_png};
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

    fn saved(self) -> &'static str {
        match self {
            Self::Screenshot => "Screenshot saved",
            Self::BugBundle => "Bug bundle saved",
        }
    }
}

#[derive(Debug)]
pub struct Outcome {
    pub kind: Kind,
    pub result: Result<PathBuf, String>,
}

struct Target {
    texture: wgpu::Texture,
    readback: Readback,
}

struct InFlight {
    kinds: Vec<Kind>,
    mapped: Arc<Mutex<Option<Result<(), String>>>>,
    started: Instant,
    stamp: String,
    scene: Option<serde_json::Value>,
}

#[derive(Default)]
pub struct Capture {
    pending: Vec<Kind>,
    in_flight: Option<InFlight>,
    target: Option<Target>,
    done: Option<Sender<Outcome>>,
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

/// `$XDG_PICTURES_DIR/Spatil`, else `~/Pictures/Spatil`.
pub fn screenshot_dir(pictures: Option<&str>, home: &Path) -> PathBuf {
    match pictures.filter(|p| !p.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("Spatil"),
        None => home.join("Pictures/Spatil"),
    }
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

/// Points `<dir>/latest` at `target` (a name inside `dir`), replacing any old link in one rename.
fn point_latest(dir: &Path, target: &Path) -> Result<(), String> {
    let name = target.file_name().ok_or("bundle has no name")?;
    let tmp = dir.join(format!(".latest-{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    std::os::unix::fs::symlink(name, &tmp).map_err(|e| format!("latest link: {e}"))?;
    std::fs::rename(&tmp, dir.join("latest")).map_err(|e| format!("latest link: {e}"))
}

fn write_screenshot(stamp: &str, width: u32, height: u32, rgba: &[u8]) -> Result<PathBuf, String> {
    let dir = screenshot_dir(std::env::var("XDG_PICTURES_DIR").ok().as_deref(), &home());
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = unique_path(&dir, &format!("spatil-{stamp}"), ".png", |p| p.exists());
    write_png(&path, width, height, rgba)?;
    Ok(path)
}

/// `frame.png`, `scene.json` and `log.txt` in a new folder, which `latest` then points at.
pub fn write_bundle(
    bugs: &Path,
    stamp: &str,
    width: u32,
    height: u32,
    rgba: &[u8],
    scene: &serde_json::Value,
    log: &str,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(bugs).map_err(|e| format!("{}: {e}", bugs.display()))?;
    let dir = unique_path(bugs, stamp, "", |p| p.exists());
    std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    write_png(&dir.join("frame.png"), width, height, rgba)?;
    let json = serde_json::to_string_pretty(scene).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("scene.json"), json + "\n").map_err(|e| format!("scene.json: {e}"))?;
    std::fs::write(dir.join("log.txt"), log).map_err(|e| format!("log.txt: {e}"))?;
    point_latest(bugs, &dir)?;
    Ok(dir)
}

struct Job {
    kinds: Vec<Kind>,
    padded: Vec<u8>,
    width: u32,
    height: u32,
    padded_row: u32,
    format: wgpu::TextureFormat,
    stamp: String,
    scene: Option<serde_json::Value>,
}

impl Job {
    fn run(self, done: Sender<Outcome>) {
        let rgba = rgba_rows(&self.padded, self.width, self.padded_row, self.format);
        for kind in self.kinds {
            let result = rgba.clone().and_then(|rgba| match kind {
                Kind::Screenshot => write_screenshot(&self.stamp, self.width, self.height, &rgba),
                Kind::BugBundle => {
                    let bugs = bugs_dir(
                        std::env::var("SPATIL_BUGS_DIR").ok().as_deref(),
                        std::env::var("XDG_STATE_HOME").ok().as_deref(),
                        &home(),
                    );
                    let scene = self.scene.clone().unwrap_or_default();
                    write_bundle(&bugs, &self.stamp, self.width, self.height, &rgba, &scene, &crate::log_ring::contents())
                }
            });
            let _ = done.send(Outcome { kind, result });
        }
    }
}

impl SpatilState {
    /// Asks for a screenshot or bundle of the next frame; refused while locked or off screen.
    pub fn request_capture(&mut self, kind: Kind) {
        if self.session_locked() {
            return self.capture_finished(Outcome { kind, result: Err("the session is locked".into()) });
        }
        if self.drm.as_ref().is_some_and(|drm| !drm.is_active()) {
            return self.capture_finished(Outcome { kind, result: Err("the output is not active (VT switched away)".into()) });
        }
        if self.capture.done.is_none() {
            let (tx, rx) = channel::<Outcome>();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
                if let Event::Msg(outcome) = event {
                    state.capture_finished(outcome);
                }
            });
            if let Err(err) = inserted {
                return self.capture_finished(Outcome { kind, result: Err(format!("no capture channel: {err}")) });
            }
            self.capture.done = Some(tx);
        }
        if !self.capture.pending.contains(&kind) {
            self.capture.pending.push(kind);
        }
    }

    /// IPC: `text` may be a deadline in Unix milliseconds. A request read after it is dropped,
    /// because a host script that gave up waiting has made its own bundle by then.
    pub fn ipc_capture(&mut self, kind: Kind, text: Option<&str>) {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        if let Some(deadline) = text.and_then(|t| t.trim().parse::<u64>().ok())
            && expired(deadline, now_ms)
        {
            tracing::info!("dropping a {} request that arrived {} ms after its deadline", kind.command(), now_ms - deadline);
            return;
        }
        self.request_capture(kind);
    }

    /// After a frame's render: draws the same frame again offscreen if a capture is waiting.
    pub fn render_capture(&mut self) {
        if self.capture.pending.is_empty() || self.capture.in_flight.is_some() {
            return;
        }
        let gpu = &mut self.wgpu_state;
        let (width, height, format) = (gpu.width.max(1), gpu.height.max(1), gpu.format);
        let fits = self.capture.target.as_ref().is_some_and(|t| {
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
            self.capture.target = Some(Target { texture, readback });
        }
        let target = self.capture.target.as_ref().unwrap();
        let view = target.texture.create_view(&wgpu::TextureViewDescriptor::default());

        // The plane's cursor is not in the frame; this copy draws it as the HUD quad instead.
        let cursor = gpu.cursor_plane_draw.clone().or_else(|| gpu.cursor_draw.clone());
        let shown = std::mem::replace(&mut gpu.cursor_draw, cursor);
        let last_frame = gpu.last_frame;
        gpu.render(&mut self.world, &view);
        gpu.last_frame = last_frame;
        gpu.cursor_draw = shown;

        let mut encoder =
            gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("capture copy") });
        target.readback.copy_from(&mut encoder, &target.texture);
        gpu.queue.submit(std::iter::once(encoder.finish()));
        let mapped = Arc::new(Mutex::new(None));
        let slot = mapped.clone();
        target.readback.map(move |result| {
            if let Ok(mut slot) = slot.lock() {
                *slot = Some(result.map_err(|e| e.to_string()));
            }
        });

        let kinds = std::mem::take(&mut self.capture.pending);
        let scene = kinds.contains(&Kind::BugBundle).then(|| self.bundle_report());
        self.capture.in_flight = Some(InFlight { kinds, mapped, started: Instant::now(), stamp: stamp_now(), scene });
    }

    /// Every frame: hands a mapped readback to a writer thread, without waiting on the GPU.
    pub fn poll_capture(&mut self) {
        let Some(flight) = self.capture.in_flight.as_ref() else { return };
        let _ = self.wgpu_state.device.poll(wgpu::PollType::Poll);
        let mapped = flight.mapped.lock().ok().and_then(|mut m| m.take());
        let timed_out = mapped.is_none() && flight.started.elapsed() > READBACK_TIMEOUT;
        if mapped.is_none() && !timed_out {
            return;
        }
        let flight = self.capture.in_flight.take().unwrap();
        let fail = |state: &mut Self, why: String| {
            for kind in &flight.kinds {
                state.capture_finished(Outcome { kind: *kind, result: Err(why.clone()) });
            }
        };
        let readback = match mapped {
            Some(Ok(())) => &self.capture.target.as_ref().unwrap().readback,
            Some(Err(why)) => {
                self.capture.target = None;
                return fail(self, format!("GPU readback failed: {why}"));
            }
            None => {
                // Dropped with its map still pending; the next capture makes a fresh one.
                self.capture.target = None;
                return fail(self, format!("GPU readback not ready after {READBACK_TIMEOUT:?}"));
            }
        };
        let padded = match readback.take_padded() {
            Ok(padded) => padded,
            Err(why) => return fail(self, why),
        };
        let job = Job {
            kinds: flight.kinds.clone(),
            padded,
            width: readback.width,
            height: readback.height,
            padded_row: readback.padded_row,
            format: readback.format,
            stamp: flight.stamp.clone(),
            scene: flight.scene.clone(),
        };
        let Some(done) = self.capture.done.clone() else { return fail(self, "no capture channel".into()) };
        let spawned = std::thread::Builder::new().name("spatil-capture".into()).spawn(move || job.run(done));
        if let Err(err) = spawned {
            fail(self, format!("cannot start the writer thread: {err}"));
        }
    }

    fn capture_finished(&mut self, outcome: Outcome) {
        let kind = outcome.kind;
        let data = match &outcome.result {
            Ok(path) => {
                let path = path.display().to_string();
                tracing::info!("{}: {path}", kind.saved());
                self.post_own_notice(kind.saved(), &path);
                serde_json::json!({ "path": path })
            }
            Err(why) => {
                tracing::warn!("{} failed: {why}", kind.command());
                self.post_own_notice("Capture failed", why);
                serde_json::json!({ "error": why })
            }
        };
        self.broadcast_event(&crate::ipc::SpatilEvent::with_data(kind.command(), data));
    }

    /// What a bug bundle's scene.json holds.
    pub fn bundle_report(&self) -> serde_json::Value {
        let backend = match crate::backend::select() {
            crate::backend::Backend::Winit => "nested",
            crate::backend::Backend::Drm => "drm",
        };
        serde_json::json!({
            "scene": self.scene_report(),
            "orb": self.orb_report(),
            "input_devices": self.input_devices_report(),
            "borrowed": self.borrowed_report(),
            "switch": self.switch_report(),
            "gesture": self.gesture_report(),
            "touch": self.touch_report(),
            "level": self.level_report(),
            "build": { "commit": env!("SPATIL_GIT_COMMIT"), "version": env!("CARGO_PKG_VERSION") },
            "backend": backend,
            "output": self.output_info.report(),
            "adapter": self.wgpu_state.adapter_name,
            "config_path": crate::config::SpatilConfig::config_path(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_past_its_deadline_has_expired() {
        assert!(expired(1_000, 1_001));
        assert!(!expired(1_000, 1_000));
        assert!(!expired(1_000, 999));
    }

    #[test]
    fn stamps_are_zero_padded() {
        assert_eq!(stamp(2026, 3, 7, 9, 5, 1), "2026-03-07_09-05-01");
    }

    #[test]
    fn directories_follow_xdg_then_home() {
        let home = Path::new("/home/u");
        assert_eq!(screenshot_dir(Some("/p"), home), PathBuf::from("/p/Spatil"));
        assert_eq!(screenshot_dir(None, home), PathBuf::from("/home/u/Pictures/Spatil"));
        assert_eq!(screenshot_dir(Some(""), home), PathBuf::from("/home/u/Pictures/Spatil"));
        assert_eq!(bugs_dir(Some("/w/bugs"), Some("/s"), home), PathBuf::from("/w/bugs"));
        assert_eq!(bugs_dir(Some(""), Some("/s"), home), PathBuf::from("/s/spatil/bugs"));
        assert_eq!(bugs_dir(None, Some("/s"), home), PathBuf::from("/s/spatil/bugs"));
        assert_eq!(bugs_dir(None, None, home), PathBuf::from("/home/u/.local/state/spatil/bugs"));
    }

    #[test]
    fn a_taken_name_gets_a_counter() {
        let dir = Path::new("/d");
        let taken = |p: &Path| p == Path::new("/d/a.png") || p == Path::new("/d/a-2.png");
        assert_eq!(unique_path(dir, "a", ".png", taken), PathBuf::from("/d/a-3.png"));
        assert_eq!(unique_path(dir, "b", ".png", taken), PathBuf::from("/d/b.png"));
    }

    #[test]
    fn a_bundle_holds_its_three_files_and_latest_follows_it() {
        let bugs = std::env::temp_dir().join(format!("spatil-bundle-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&bugs);
        let rgba = vec![255u8; 2 * 2 * 4];
        let scene = serde_json::json!({ "scene": {} });
        let first = write_bundle(&bugs, "2026-01-01_00-00-00", 2, 2, &rgba, &scene, "a line\n").unwrap();
        let second = write_bundle(&bugs, "2026-01-01_00-00-00", 2, 2, &rgba, &scene, "a line\n").unwrap();
        assert_ne!(first, second, "the same second gets its own folder");
        for name in ["frame.png", "scene.json", "log.txt"] {
            assert!(second.join(name).is_file(), "{name}");
        }
        assert_eq!(std::fs::read_link(bugs.join("latest")).unwrap(), PathBuf::from(second.file_name().unwrap()));
        std::fs::remove_dir_all(&bugs).unwrap();
    }
}
