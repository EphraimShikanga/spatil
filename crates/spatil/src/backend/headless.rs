//! Spatil without a window: each output draws into a texture of its own that nobody is shown.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use spatil_config::SpatilConfig;
use spatil_hud::render::snapshot::FORMAT;

use crate::backend::{self, OutputTarget, nested};
use crate::output::OutputInfo;
use crate::outputs::{NewOutput, OutputRequest, OutputSpec};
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
    timer: Option<RegistrationToken>,
    pub(super) dark_shown: bool,
}

impl HeadlessTarget {
    fn new(gpu: &WgpuState, width: u32, height: u32) -> Self {
        Self { view: picture(gpu, width, height), on_gpu: Arc::default(), timer: None, dark_shown: false }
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
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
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

    /// Output `index` draws from now on, at its refresh rate.
    pub(crate) fn headless_rejoin(&mut self, index: usize) {
        let Some(slot) = self.outputs.get_mut(index) else { return };
        let (name, refresh) = (slot.info.name.clone(), slot.info.current.refresh.max(1000));
        let OutputTarget::Headless(target) = &mut slot.target else { return };
        target.dark_shown = false;
        let period = Duration::from_secs(1000) / refresh as u32;
        let beating = target.timer.take();
        if let Some(timer) = beating {
            self.loop_handle.remove(timer);
        }
        let inserted = self.loop_handle.insert_source(Timer::immediate(), move |due, _, state: &mut SpatilState| {
            let Some(index) = state.outputs.index_of(&name) else { return TimeoutAction::Drop };
            state.headless_frame(index);
            TimeoutAction::ToInstant(next_due(due, Instant::now(), period))
        });
        match (inserted, self.outputs.get_mut(index).map(|s| &mut s.target)) {
            (Ok(token), Some(OutputTarget::Headless(target))) => target.timer = Some(token),
            (Err(err), _) => tracing::error!("no timer for the frames of a headless output: {err}"),
            _ => {}
        }
    }

    pub(crate) fn park_headless(&mut self, target: &mut HeadlessTarget) {
        if let Some(timer) = target.timer.take() {
            self.loop_handle.remove(timer);
        }
    }

    fn headless_frame(&mut self, index: usize) {
        if self.output_dark(index) {
            return;
        }
        self.draw_frame(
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
    }

    fn serve_headless_requests(&mut self) {
        let requests = std::mem::take(&mut self.outputs.requests);
        if requests.is_empty() {
            return;
        }
        for request in requests {
            match request {
                OutputRequest::Add(spec) => self.add_headless(spec),
                OutputRequest::Remove(name) => match self.detach_output(&name) {
                    Ok(slot) => {
                        if let OutputTarget::Headless(mut target) = slot.target {
                            self.park_headless(&mut target);
                        }
                    }
                    Err(err) => tracing::warn!("debug_output_remove: {err}"),
                },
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
