//! Test builds only: does another thread's submit take the semaphore meant for a frame?

use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::scanout_fence::FenceExporter;

const FRAMES_PER_RATE: u32 = 300;
/// Gaps between the other thread's submits, in microseconds. The first is the control.
const RATES: [(&str, u64); 4] = [("no other thread", OFF), ("100/s", 10_000), ("1000/s", 1_000), ("back to back", 0)];
const OFF: u64 = u64::MAX;
/// Below this, the two signals of one submit being noticed apart explains the gap.
const NOISE: Duration = Duration::from_micros(100);
const GIVE_UP: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
enum Order {
    /// Stage the semaphore, then submit the frame.
    StageFirst,
    /// Submit the frame, stage, then an empty submit, as the scanout fence does.
    FrameFirst,
}

#[derive(Default)]
struct Tally {
    frames: u32,
    early: Vec<Duration>,
    late: Vec<Duration>,
}

pub struct FenceRace {
    exporter: FenceExporter,
    gap: Arc<AtomicU64>,
    frame: u32,
    rate: usize,
    tallies: [[Tally; 2]; RATES.len()],
}

impl FenceRace {
    pub fn start(device: wgpu::Device, queue: wgpu::Queue, exporter: FenceExporter) -> Self {
        let gap = Arc::new(AtomicU64::new(OFF));
        let shared = gap.clone();
        std::thread::spawn(move || other_thread(&device, &queue, &shared));
        Self { exporter, gap, frame: 0, rate: 0, tallies: Default::default() }
    }

    /// Submits a frame with a semaphore, and times the fence against the frame itself.
    pub fn submit(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: wgpu::CommandBuffer) {
        if self.rate == RATES.len() {
            queue.submit([frame]);
            return;
        }
        let order = if self.frame.is_multiple_of(2) { Order::StageFirst } else { Order::FrameFirst };
        match self.race(device, queue, frame, order) {
            Ok((fence, done)) => {
                let tally = &mut self.tallies[self.rate][order as usize];
                tally.frames += 1;
                if done > fence + NOISE {
                    tally.early.push(done - fence);
                } else if fence > done + NOISE {
                    tally.late.push(fence - done);
                }
            }
            Err(err) => tracing::error!("fence race: {err}"),
        }
        self.frame += 1;
        if self.frame == FRAMES_PER_RATE {
            self.frame = 0;
            self.rate += 1;
            self.gap.store(RATES.get(self.rate).map_or(OFF, |r| r.1), Ordering::Relaxed);
            if self.rate == RATES.len() {
                tracing::info!("fence race result: {}", self.report());
            }
        }
    }

    /// How long after the submits the fence signalled, and the frame finished.
    fn race(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: wgpu::CommandBuffer,
        order: Order,
    ) -> Result<(Duration, Duration), String> {
        let semaphore = self.exporter.semaphore()?;
        let index = match order {
            Order::StageFirst => {
                self.exporter.stage(semaphore)?;
                queue.submit([frame])
            }
            Order::FrameFirst => {
                let index = queue.submit([frame]);
                self.exporter.stage(semaphore)?;
                queue.submit([]);
                index
            }
        };
        let fd = self.exporter.export(semaphore)?;
        let started = Instant::now();
        let (mut fence, mut done) = (None, None);
        while fence.is_none() || done.is_none() {
            // The fence first: seen signalled, then the frame seen unfinished, is early for sure.
            if fence.is_none() && signalled(fd.as_ref()) {
                fence = Some(started.elapsed());
            }
            let now = wgpu::PollType::Wait { submission_index: Some(index.clone()), timeout: Some(Duration::ZERO) };
            if done.is_none() && device.poll(now).is_ok() {
                done = Some(started.elapsed());
            }
            if started.elapsed() > GIVE_UP {
                return Err("a frame or its fence never finished".into());
            }
        }
        self.exporter.recycle(semaphore);
        Ok((fence.unwrap_or_default(), done.unwrap_or_default()))
    }

    fn report(&self) -> Value {
        let gaps = |gaps: &[Duration]| {
            let mut ms: Vec<f64> = gaps.iter().map(|d| (d.as_secs_f64() * 1e6).round() / 1e3).collect();
            ms.sort_by(f64::total_cmp);
            json!({ "n": ms.len(), "p50_ms": ms.get(ms.len() / 2), "max_ms": ms.last() })
        };
        let row = |t: &Tally| json!({ "frames": t.frames, "early": gaps(&t.early), "late": gaps(&t.late) });
        let rows = RATES.iter().zip(&self.tallies);
        rows.map(|((name, _), [stage, frame])| json!({ "rate": name, "stage_first": row(stage), "frame_first": row(frame) }))
            .collect()
    }
}

fn signalled(fd: Option<&OwnedFd>) -> bool {
    let Some(fd) = fd else { return true };
    let mut poll = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one valid pollfd, and a zero timeout.
    unsafe { libc::poll(&mut poll, 1, 0) == 1 }
}

/// Small unrelated GPU jobs, one at a time.
fn other_thread(device: &wgpu::Device, queue: &wgpu::Queue, gap: &AtomicU64) {
    let usage = wgpu::BufferUsages::COPY_DST;
    let scratch = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 65536, usage, mapped_at_creation: false });
    loop {
        let gap = gap.load(Ordering::Relaxed);
        if gap == OFF {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&scratch, 0, None);
        let index = queue.submit([encoder.finish()]);
        let _ = device.poll(wgpu::PollType::Wait { submission_index: Some(index), timeout: Some(GIVE_UP) });
        std::thread::sleep(Duration::from_micros(gap));
    }
}
