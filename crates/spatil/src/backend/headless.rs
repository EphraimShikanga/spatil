//! Spatil without a window: each output draws into a texture of its own that nobody is shown.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use spatil_config::SpatilConfig;
use spatil_hud::render::snapshot::{FORMAT, Readback, rgba_rows, write_png};

use crate::backend::straight::MadeUp;
use crate::backend::{self, OutputTarget, nested};
use crate::output::OutputInfo;
use crate::outputs::{NewOutput, OutputRequest, OutputSpec};
use crate::redraw::Painted;
use crate::renderer::WgpuState;
use crate::state::SpatilState;

const FIRST: OutputSpec = OutputSpec { width: 1920, height: 1080, scale: 1.0 };
const REFRESH_MHZ: i32 = 60_000;
/// One being drawn and one waiting, as a window's swapchain allows.
const FRAMES_ON_GPU: usize = 2;

pub struct HeadlessTarget {
    view: wgpu::TextureView,
    /// Frames the GPU hasn't finished.
    on_gpu: Arc<AtomicUsize>,
    /// When the last frame was there: the next ones keep to its beat.
    beat: Option<Instant>,
    pub(super) dark_shown: bool,
    /// `debug_screen`'s.
    pub(super) made_up: Option<MadeUp>,
}

impl HeadlessTarget {
    fn new(gpu: &WgpuState, width: u32, height: u32) -> Self {
        Self { view: picture(gpu, width, height), on_gpu: Arc::default(), beat: None, dark_shown: false, made_up: None }
    }
}

fn picture(gpu: &WgpuState, width: u32, height: u32) -> wgpu::TextureView {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("headless output"),
        size: wgpu::Extent3d { width: width.max(1), height: height.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: gpu.format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// When the next frame is due: on the beat that `due` was on, leaving out the ones missed.
fn next_due(due: Instant, now: Instant, period: Duration) -> Instant {
    let missed = now.saturating_duration_since(due).as_nanos() / period.as_nanos().max(1);
    due + period * (missed as u32 + 1)
}

impl SpatilState {
    fn add_headless(&mut self, spec: OutputSpec) {
        let name = self.next_nested_name();
        let mut info = OutputInfo::nested(spec.width as i32, spec.height as i32, REFRESH_MHZ);
        info.name = name.clone();
        let target = OutputTarget::Headless(HeadlessTarget::new(&self.wgpu_state, spec.width, spec.height));
        self.add_output(NewOutput { info, target, target_size: (spec.width, spec.height) });
        self.note_scale(&name, spec);
        if let Some(index) = self.outputs.index_of(&name) {
            self.headless_rejoin(index);
        }
    }

    /// Output `index` draws from now on.
    pub(crate) fn headless_rejoin(&mut self, index: usize) {
        let Some(slot) = self.outputs.get_mut(index) else { return };
        let OutputTarget::Headless(target) = &mut slot.target else { return };
        (target.dark_shown, target.beat) = (false, None);
        self.wake("a screen");
    }

    pub(crate) fn paint_headless(&mut self, index: usize) -> Painted {
        let shown = self.draw_frame(
            index,
            |state, index| {
                // Only asks: a frame is left out rather than waited for.
                let _ = state.wgpu_state.device.poll(wgpu::PollType::Poll);
                let OutputTarget::Headless(target) = &state.outputs.get(index)?.target else { return None };
                if target.on_gpu.load(Ordering::Acquire) >= FRAMES_ON_GPU {
                    return None;
                }
                target.on_gpu.fetch_add(1, Ordering::AcqRel);
                Some((target.on_gpu.clone(), target.view.clone()))
            },
            |state, _, on_gpu| {
                state.wgpu_state.queue.on_submitted_work_done(move || {
                    on_gpu.fetch_sub(1, Ordering::AcqRel);
                });
            },
        );
        if !shown {
            return Painted::Not;
        }
        let (now, period) = (Instant::now(), self.period_of(index));
        let straight = self.outputs.get(index).is_some_and(|slot| slot.last_frame.straight);
        let Some(OutputTarget::Headless(target)) = self.outputs.get_mut(index).map(|slot| &mut slot.target) else { return Painted::Not };
        if straight && target.made_up.as_ref().is_some_and(MadeUp::swallows) {
            return Painted::Lost;
        }
        // Not on the beat of a frame before a rest: this one would be there too soon.
        let there = target.beat.filter(|beat| now < *beat + period).map_or(now + period, |beat| next_due(beat, now, period));
        target.beat = Some(there);
        Painted::Until(there)
    }

    /// For tests: what output `name` shows now, as a PNG at `path`. Only here, where nobody types a
    /// real password, and not while one is asked for.
    pub(crate) fn debug_picture(&mut self, path: &str, name: Option<&str>) -> Result<(), String> {
        if self.shell.password.is_open() {
            return Err("a password is asked for".into());
        }
        let slot = name.map_or_else(|| self.outputs.primary(), |name| self.outputs.by_name(name)).ok_or("no such output")?;
        let OutputTarget::Headless(target) = &slot.target else { return Err("only without a window".into()) };
        let (texture, gpu) = (target.view.texture(), &self.wgpu_state);
        let readback = Readback::new(&gpu.device, texture.width(), texture.height(), texture.format());
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        readback.copy_from(&mut encoder, texture);
        gpu.queue.submit([encoder.finish()]);
        readback.map(|_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
        let rows = rgba_rows(&readback.take_padded()?, readback.width, readback.padded_row, readback.format)?;
        write_png(Path::new(path), readback.width, readback.height, &rows)
    }

    fn serve_headless_requests(&mut self) {
        let requests = std::mem::take(&mut self.outputs.requests);
        if requests.is_empty() {
            return;
        }
        for request in requests {
            match request {
                OutputRequest::Add(spec) => self.add_headless(spec),
                OutputRequest::Remove(name) => {
                    if let Err(err) = self.detach_output(&name) {
                        tracing::warn!("debug_output_remove: {err}");
                    }
                }
                OutputRequest::Resize(name, width, height) => {
                    let view = picture(&self.wgpu_state, width, height);
                    match self.outputs.by_name_mut(&name).map(|s| &mut s.target) {
                        Some(OutputTarget::Headless(target)) => target.view = view,
                        _ => {
                            tracing::warn!("debug_output_resize: no output called {name}");
                            continue;
                        }
                    }
                    self.nested_resized(&name, width, height, REFRESH_MHZ);
                }
            }
        }
        self.outputs_changed();
    }
}

pub fn run(config: SpatilConfig) {
    if let Err(err) = try_run(config) {
        tracing::error!("Spatil cannot start: {err}");
        std::process::exit(1);
    }
}

fn try_run(config: SpatilConfig) -> Result<(), String> {
    let backend::Harness { mut calloop, display_handle, config_watcher: _config_watcher, socket_name } =
        backend::harness(&config)?;
    let mut specs = nested::specs(&config);
    if specs.is_empty() {
        specs.push(FIRST);
    }
    let (adapter, device, queue) = spatil_hud::render::gpu::headless(crate::renderer::device_features)?;
    let gpu = WgpuState::from_device(device, queue, &adapter, FORMAT, specs[0].width, specs[0].height, &config);
    backend::export_socket(&socket_name);

    let mut state = SpatilState::new(display_handle, calloop.handle(), calloop.get_signal(), gpu, config);
    for spec in specs {
        state.add_headless(spec);
    }
    state.begin_session();
    state.note_borrowing_ignored();
    state.apply_enabled();
    state.outputs_settled();
    calloop
        .run(None, &mut state, |state| {
            state.serve_headless_requests();
            state.paint_screens();
            state.send_answers();
            if state.should_quit {
                state.loop_signal.stop();
            }
        })
        .map_err(|e| format!("event loop: {e}"))?;
    state.shutdown();
    Ok(())
}

#[cfg(test)]
#[path = "../tests/backend/headless.rs"]
mod tests;
