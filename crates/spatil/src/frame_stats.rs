use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const WINDOW: usize = 1200;
const LOG_EVERY: Duration = Duration::from_secs(5);
const LATE_FACTOR: f32 = 1.5;

#[derive(Default)]
struct Series(VecDeque<f32>);

impl Series {
    fn push(&mut self, ms: f32) {
        if self.0.len() == WINDOW {
            self.0.pop_front();
        }
        self.0.push_back(ms);
    }

    fn summary(&self) -> Value {
        if self.0.is_empty() {
            return Value::Null;
        }
        let mut sorted: Vec<f32> = self.0.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let last = sorted.len() - 1;
        let at = |p: f32| round(sorted[(last as f32 * p).round() as usize]);
        let avg = sorted.iter().sum::<f32>() / sorted.len() as f32;
        json!({
            "n": sorted.len(),
            "avg": round(avg),
            "p50": at(0.50),
            "p95": at(0.95),
            "p99": at(0.99),
            "max": round(sorted[last]),
        })
    }
}

fn round(ms: f32) -> f64 {
    (f64::from(ms) * 1000.0).round() / 1000.0
}

fn ms(d: Duration) -> f32 {
    d.as_secs_f32() * 1000.0
}

pub struct FrameSample {
    pub tick: Duration,
    pub render_cpu: Duration,
    pub gpu_wait: Option<Duration>,
    /// The display waits on a fence for this frame, not the CPU.
    pub fenced: bool,
    pub total: Duration,
}

pub struct FrameStats {
    tick: Series,
    render_cpu: Series,
    gpu_wait: Series,
    gpu_done: Series,
    frame: Series,
    interval: Series,
    frames: u64,
    fenced: u64,
    skipped: u64,
    late: u64,
    missed_refreshes: u64,
    /// Times it had nothing to draw. The pause after it is not a late frame.
    rests: u64,
    refresh_hz: Option<u32>,
    since: Instant,
    log: bool,
    last_log: Instant,
}

/// What client commits cost, whichever output shows them.
#[derive(Default)]
pub struct CommitStats {
    shm_upload: Series,
    shm_commits: u64,
    /// Those of them that copied only what had changed.
    shm_partial: u64,
    shm_bytes: u64,
    dmabuf_commits: u64,
}

impl CommitStats {
    pub fn record_shm_upload(&mut self, took: Duration, bytes: u64, partial: bool) {
        self.shm_commits += 1;
        self.shm_partial += u64::from(partial);
        self.shm_bytes += bytes;
        self.shm_upload.push(ms(took));
    }

    pub fn record_dmabuf_commit(&mut self) {
        self.dmabuf_commits += 1;
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

impl FrameStats {
    pub fn new(log: bool) -> Self {
        let now = Instant::now();
        Self {
            tick: Series::default(),
            render_cpu: Series::default(),
            gpu_wait: Series::default(),
            gpu_done: Series::default(),
            frame: Series::default(),
            interval: Series::default(),
            frames: 0,
            fenced: 0,
            skipped: 0,
            late: 0,
            missed_refreshes: 0,
            rests: 0,
            refresh_hz: None,
            since: now,
            log,
            last_log: now,
        }
    }

    pub fn set_refresh_hz(&mut self, hz: u32) {
        self.refresh_hz = (hz > 0).then_some(hz);
    }

    pub fn record_frame(&mut self, sample: FrameSample, commits: &CommitStats) {
        self.frames += 1;
        self.fenced += u64::from(sample.fenced);
        self.tick.push(ms(sample.tick));
        self.render_cpu.push(ms(sample.render_cpu));
        if let Some(wait) = sample.gpu_wait {
            self.gpu_wait.push(ms(wait));
        }
        self.frame.push(ms(sample.total));
        self.maybe_log(commits);
    }

    /// A fenced frame's GPU work finished, `took` after its last submit.
    pub fn record_gpu_done(&mut self, took: Duration) {
        self.gpu_done.push(ms(took));
    }

    pub fn record_interval(&mut self, interval_ms: f32) {
        if interval_ms <= 0.0 {
            return;
        }
        self.interval.push(interval_ms);
        if let Some(hz) = self.refresh_hz {
            let period = 1000.0 / hz as f32;
            if interval_ms > period * LATE_FACTOR {
                self.late += 1;
                self.missed_refreshes += ((interval_ms / period).round() as u64).saturating_sub(1);
            }
        }
    }

    pub fn record_rest(&mut self) {
        self.rests += 1;
    }

    pub fn record_skipped(&mut self) {
        self.skipped += 1;
    }

    pub fn reset(&mut self) {
        let (refresh_hz, log) = (self.refresh_hz, self.log);
        *self = Self::new(log);
        self.refresh_hz = refresh_hz;
    }

    pub fn report(&self, backend: &str, dmabuf_advertised: bool, commits: &CommitStats) -> Value {
        json!({
            "backend": backend,
            "dmabuf_advertised": dmabuf_advertised,
            "refresh_hz": self.refresh_hz,
            "seconds": round(self.since.elapsed().as_secs_f32()),
            "window": WINDOW,
            "frames": self.frames,
            "fenced_frames": self.fenced,
            "skipped_frames": self.skipped,
            "late_frames": self.late,
            "missed_refreshes": self.missed_refreshes,
            "rests": self.rests,
            "shm_commits": commits.shm_commits,
            "shm_partial": commits.shm_partial,
            "shm_bytes": commits.shm_bytes,
            "dmabuf_commits": commits.dmabuf_commits,
            "tick_ms": self.tick.summary(),
            "render_cpu_ms": self.render_cpu.summary(),
            "gpu_wait_ms": self.gpu_wait.summary(),
            "gpu_done_ms": self.gpu_done.summary(),
            "frame_ms": self.frame.summary(),
            "vblank_interval_ms": self.interval.summary(),
            "shm_upload_ms": commits.shm_upload.summary(),
        })
    }

    fn maybe_log(&mut self, commits: &CommitStats) {
        if !self.log || self.last_log.elapsed() < LOG_EVERY {
            return;
        }
        self.last_log = Instant::now();
        let (frame, wait, interval, upload) = (
            self.frame.summary(),
            self.gpu_wait.summary(),
            self.interval.summary(),
            commits.shm_upload.summary(),
        );
        tracing::info!(
            target: "spatil::frame_stats",
            "{} frames | frame p50 {} p95 {} max {} | gpu wait p95 {} | interval p95 {} | \
             late {} missed {} skipped {} | shm uploads {} (p95 {}) dmabuf commits {}",
            self.frames,
            frame["p50"],
            frame["p95"],
            frame["max"],
            wait["p95"],
            interval["p95"],
            self.late,
            self.missed_refreshes,
            self.skipped,
            commits.shm_commits,
            upload["p95"],
            commits.dmabuf_commits,
        );
    }
}

#[cfg(test)]
#[path = "tests/frame_stats.rs"]
mod tests;
