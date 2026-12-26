use smithay::backend::allocator::dmabuf::{AsDmabuf, Dmabuf};
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBuffer, GbmBufferFlags, GbmDevice};
use smithay::backend::allocator::{Buffer as _, Fourcc, Modifier};
use std::time::{Duration, Instant};

use smithay::backend::drm::gbm::{GbmFramebuffer, framebuffer_from_bo};
use smithay::backend::drm::{
    DrmDevice, DrmDeviceFd, DrmEvent, DrmEventMetadata, DrmEventTime, DrmNode, DrmSurface, NodeType,
    PlaneConfig, PlaneState,
};
use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::{Event as SessionEvent, Session};
use smithay::backend::udev::{self, UdevBackend, UdevEvent};
use smithay::reexports::drm::buffer::{Buffer as _, DrmFourcc};
use smithay::reexports::drm::control::dumbbuffer::DumbBuffer;
use smithay::reexports::drm::control::{Device as ControlDevice, Mode, ModeTypeFlags, connector, crtc, plane};
use smithay::reexports::input::Libinput;
use smithay::reexports::rustix::fs::OFlags;
use smithay::output::{Mode as OutputMode, Subpixel};
use smithay::utils::{DeviceFd, Rectangle, Size, Transform};
use spatil_config::SpatilConfig;
use spatil_hud::render::gpu;

use crate::backend::{self, BackendState, OutputTarget};
use crate::backend::scanout_fence;
use crate::cursor::CursorImage;
use crate::outputs::NewOutput;
use crate::output::{EdidIdentity, ModeCandidate, OutputInfo, parse_mode_spec, select_mode};
use crate::frame_stats::FrameSample;
use crate::renderer::{self, WgpuState};
use crate::state::SpatilState;

/// Round-robin depth; a buffer's flip always completes before we return to it.
const RING_LEN: usize = 3;

/// Upper bound on waiting for a frame's GPU work. Generous for a ~16 ms frame; if it
/// trips, the GPU is wedged and we must not block the event loop (see the wait below).
pub(super) const GPU_WAIT_TIMEOUT: Duration = Duration::from_secs(2);

struct ScanoutBuffer {
    _bo: GbmBuffer, // owns the GBM allocation the view + fb alias
    view: wgpu::TextureView,
    framebuffer: GbmFramebuffer,
}

/// Two buffers written alternately, so the plane never scans out a half-written image.
struct HwCursor {
    buffers: [DumbBuffer; 2],
    plane: (u32, u32),
    front: usize,
    hotspot: (i32, i32),
    /// The content on the plane and the night-light fill it was tinted with.
    shown: Option<(String, [u8; 3])>,
    armed: bool,
    /// `set_cursor2` failed once: the HUD quad draws every cursor from then on.
    refused: bool,
}

/// The device every output shares: the seat session, the DRM device and its allocator.
pub struct DrmBackend {
    session: LibSeatSession,
    device: DrmDevice,
    _gbm: GbmDevice<DrmDeviceFd>, // keeps the buffers/framebuffers valid
    drm_fd: DrmDeviceFd,
    allocator: GbmAllocator<DrmDeviceFd>,
    render_mods: Vec<Modifier>,
    /// False while switched away to another VT.
    active: bool,
}

/// One connector on its CRTC: what an output slot scans out through.
pub struct DrmTarget {
    surface: DrmSurface,
    connector: connector::Handle,
    /// The connector's modes, in the order `OutputInfo::modes` lists them.
    modes: Vec<Mode>,
    /// A mode change from hot reload, applied at the next vblank, when no flip is pending.
    pending_mode: Option<Mode>,
    crtc: crtc::Handle,
    ring: Vec<ScanoutBuffer>,
    mode_size: (i32, i32),
    /// Plugged in; an unplugged connector pauses its scanout.
    connected: bool,
    /// The screen is on (not off for idle, the lid or a client).
    powered: bool,
    /// Turning the CRTC off failed (a flip was still in flight); tried again at its vblank.
    clear_pending: bool,
    cursor: Option<HwCursor>,
    /// A frame drawn while locked is queued for scanout; its vblank means it is on screen.
    locked_flip: bool,
    /// The plane takes a fence, and has not refused one.
    fences: bool,
}

pub fn run(config: SpatilConfig) {
    if let Err(err) = try_run(config) {
        tracing::error!("Spatil cannot start on this screen: {err}");
        std::process::exit(1);
    }
}

/// libseat gives no error kind, only its own log line, so the likely causes are named.
pub fn no_session(err: &dyn std::fmt::Display) -> String {
    format!(
        "no seat session ({err}): another compositor already controls this seat, or this is not \
         a logged-in text console (logind or seatd must hand Spatil the seat)"
    )
}

/// Opening the GPU or becoming DRM master failed.
pub fn display_busy(what: &str, path: &std::path::Path, err: &dyn std::fmt::Display) -> String {
    format!("{what} {} failed ({err}): another compositor holds the display, or this console is not in front", path.display())
}

fn try_run(config: SpatilConfig) -> Result<(), String> {
    let (mut session, session_notifier) = LibSeatSession::new().map_err(|e| no_session(&e))?;
    let seat_name = session.seat();
    tracing::info!("session on seat {seat_name}");

    let path = udev::primary_gpu(&seat_name)
        .map_err(|e| format!("primary_gpu query failed: {e}"))?
        .or_else(|| {
            udev::all_gpus(&seat_name)
                .ok()
                .and_then(|mut v| (!v.is_empty()).then(|| v.remove(0)))
        })
        .ok_or_else(|| "no GPU found".to_string())?;
    tracing::info!("primary GPU: {}", path.display());

    let kms_node = DrmNode::from_path(&path).map_err(|e| format!("not a DRM node: {e}"))?;
    let render_dev = kms_node
        .node_with_type(NodeType::Render)
        .and_then(|r| r.ok())
        .map(|n| n.dev_id());

    let fd = session
        .open(
            &path,
            OFlags::RDWR | OFlags::CLOEXEC | OFlags::NONBLOCK,
        )
        .map_err(|e| display_busy("opening", &path, &e))?;
    let drm_fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let (mut drm, drm_notifier) =
        DrmDevice::new(drm_fd.clone(), true).map_err(|e| display_busy("taking DRM master on", &path, &e))?;
    let gbm = GbmDevice::new(drm_fd.clone()).map_err(|e| format!("GbmDevice::new: {e}"))?;

    let usable = usable_outputs(&drm, &config)?;
    for picked in &usable {
        let (w, h) = picked.mode.size();
        tracing::info!(
            "output: {} ({} {}, serial {:?}, {}x{} mm) mode {w}x{h}@{:.3}Hz crtc {:?}",
            picked.info.name,
            picked.info.make,
            picked.info.model,
            picked.info.serial,
            picked.info.size_mm.0,
            picked.info.size_mm.1,
            picked.info.current.refresh as f64 / 1000.0,
            picked.crtc,
        );
    }
    let (mw, mh) = usable.first().ok_or("no connected connector with a usable CRTC found")?.mode.size();

    let instance = gpu::vulkan_instance();
    let adapter = pick_adapter(&instance, render_dev)?;
    tracing::info!("wgpu adapter: {}", adapter.get_info().name);
    if !adapter
        .features()
        .contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF)
    {
        return Err("adapter lacks VULKAN_EXTERNAL_MEMORY_DMA_BUF -- cannot scan out".into());
    }
    let features = renderer::device_features(&adapter);
    let fenced = config.debug.scanout_fence.then(|| scanout_fence::open_device(&adapter, features));
    let (device, queue, exporter) = match fenced {
        Some(Ok((device, queue, exporter))) => (device, queue, Some(exporter)),
        other => {
            if let Some(Err(err)) = other {
                tracing::warn!("no scanout fence ({err}); waiting for the GPU on the CPU");
            }
            let (device, queue) = pollster::block_on(gpu::request_device(&adapter, features));
            (device, queue, None)
        }
    };

    // Only modifiers the driver says it can rasterize sRGB into. Never widen this set:
    // rendering into an unadvertised modifier (e.g. Linear on NVIDIA) hangs the GPU
    // rather than erroring, which strands the display
    let render_mods = renderer::query_render_modifiers(&adapter);
    if render_mods.is_empty() {
        return Err(
            "adapter advertises no scanout-renderable modifier for Bgra8UnormSrgb -- \
             cannot render to this display"
                .into(),
        );
    }
    tracing::info!(
        "renderable scanout modifiers: {render_mods:?} (Linear supported: {})",
        render_mods.contains(&Modifier::Linear)
    );

    // XRGB8888 scanout -> Bgra8UnormSrgb, matching the client dmabuf-import format.
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let wgpu_state = WgpuState::from_device(
        device,
        queue,
        &adapter,
        format,
        mw as u32,
        mh as u32,
        &config,
    );

    let mut allocator =
        GbmAllocator::new(gbm.clone(), GbmBufferFlags::SCANOUT | GbmBufferFlags::RENDERING);
    let mut targets = Vec::new();
    for (i, picked) in usable.into_iter().enumerate() {
        match scanout_target(&mut drm, &drm_fd, &mut allocator, &render_mods, &wgpu_state.device, &picked) {
            Ok(target) => targets.push((picked.info, target, picked.enabled)),
            // Without the primary there is nothing to show; a second screen can stay dark.
            Err(err) if i == 0 => return Err(err),
            Err(err) => tracing::warn!("{} stays dark: {err}", picked.info.name),
        }
    }

    let backend::Harness {
        mut calloop,
        display_handle,
        config_watcher,
        socket_name,
    } = backend::harness(&config)?;
    let _config_watcher = config_watcher;
    backend::export_socket(&socket_name);

    let mut state = SpatilState::new(
        display_handle,
        calloop.handle(),
        calloop.get_signal(),
        wgpu_state,
        config,
    );
    state.note_borrowing_ignored();
    if exporter.is_some() {
        tracing::info!("scanout fence on: the display waits for the GPU");
        state.scanout_fences.exporter = exporter;
        state.watch_for_hangs();
    }
    state.backend = BackendState::Drm(Box::new(DrmBackend {
        session: session.clone(),
        device: drm,
        _gbm: gbm,
        drm_fd,
        allocator,
        render_mods,
        active: true,
    }));
    for (info, target, enabled) in targets {
        let (w, h) = target.mode_size;
        let new = NewOutput { info, target: OutputTarget::Drm(Box::new(target)), target_size: (w as u32, h as u32) };
        if enabled {
            state.add_output(new);
        } else {
            state.hold_disabled(new);
        }
    }

    let mut libinput = Libinput::new_with_udev(LibinputSessionInterface::from(session.clone()));
    libinput
        .udev_assign_seat(&seat_name)
        .map_err(|()| "failed to assign libinput seat".to_string())?;
    // The context is refcounted: the backend gets a clone, the original moves into
    // the session closure to suspend/resume the same context on VT switch.
    let libinput_backend = LibinputInputBackend::new(libinput.clone());
    calloop
        .handle()
        .insert_source(libinput_backend, |event, _, state: &mut SpatilState| {
            state.process_input_event(event);
        })
        .map_err(|e| format!("insert libinput source: {e}"))?;

    calloop
        .handle()
        .insert_source(session_notifier, move |event, _, state: &mut SpatilState| {
            let Some(drm) = state.backend.drm_mut() else { return };
            match event {
                SessionEvent::PauseSession => {
                    tracing::info!("session paused (VT switch away)");
                    drm.active = false;
                    drm.device.pause();
                    libinput.suspend();
                }
                SessionEvent::ActivateSession => {
                    tracing::info!("session activated (VT switch back)");
                    if libinput.resume().is_err() {
                        tracing::error!("failed to resume libinput after VT switch");
                    }
                    if let Err(err) = drm.device.activate(true) {
                        tracing::error!("failed to re-activate DRM device: {err}");
                    }
                    drm.active = true;
                    state.handle_connector_hotplug();
                    if state.screen_off() {
                        state.set_output_power(true, crate::familiar::output_power::PowerCause::Session);
                    } else {
                        state.restart_scanout();
                    }
                }
            }
        })
        .map_err(|e| format!("insert session source: {e}"))?;

    calloop
        .handle()
        .insert_source(
            drm_notifier,
            |event, meta: &mut Option<DrmEventMetadata>, state: &mut SpatilState| {
                if let DrmEvent::VBlank(crtc) = event {
                    let Some(index) = state.drm_slot(crtc) else { return };
                    let ts = meta.as_ref().and_then(|m| match m.time {
                        DrmEventTime::Monotonic(d) => Some(d),
                        DrmEventTime::Realtime(_) => None,
                    });
                    state.frame_presented(index, ts, meta.as_ref().map_or(0, |m| m.sequence));
                    let dt_ms = state.vblank_dt_ms(index, ts);
                    let locked_flip = state
                        .outputs
                        .get_mut(index)
                        .and_then(|s| s.target.drm_mut())
                        .is_some_and(|t| std::mem::take(&mut t.locked_flip));
                    if locked_flip {
                        state.lock_frame_presented(index);
                    }
                    state.render_drm_frame(index, dt_ms, false);
                }
            },
        )
        .map_err(|e| format!("insert drm source: {e}"))?;

    // a udev change on our card signals a connector plug/unplug.
    let our_device = state.backend.drm().map(|d| d.device.device_id());
    let udev = UdevBackend::new(&seat_name).map_err(|e| format!("UdevBackend::new: {e}"))?;
    calloop
        .handle()
        .insert_source(udev, move |event, _, state: &mut SpatilState| {
            if let UdevEvent::Changed { device_id } = event
                && Some(device_id) == our_device
            {
                state.handle_connector_hotplug();
            }
        })
        .map_err(|e| format!("insert udev source: {e}"))?;

    state.outputs_settled();
    state.begin_session();

    // First frame does the modeset via commit(); vblanks drive the rest.
    for index in 0..state.outputs.len() {
        state.render_drm_frame(index, 0.0, true);
    }

    tracing::info!("DRM backend up; entering event loop");
    calloop
        .run(None, &mut state, |state| {
            if state.should_quit {
                state.loop_signal.stop();
            }
        })
        .map_err(|e| format!("event loop: {e}"))?;
    state.shutdown();
    Ok(())
}

impl SpatilState {
    /// The output scanning out through `crtc`.
    pub fn drm_slot(&self, crtc: crtc::Handle) -> Option<usize> {
        self.outputs.iter().position(|s| s.target.drm().is_some_and(|t| t.crtc == crtc))
    }

    pub fn render_drm_frame(&mut self, index: usize, dt_ms: f32, initial: bool) {
        if !self.backend.active() {
            return;
        }
        {
            let Some(slot) = self.outputs.get_mut(index) else { return };
            let vblank = &mut slot.vblank;
            let Some(target) = slot.target.drm_mut() else { return };
            if !target.connected {
                return;
            }
            if !target.powered {
                if target.clear_pending {
                    target.clear_output(vblank);
                }
                return;
            }
        }

        let _retired_ring = self.apply_pending_mode(index);
        let started = Instant::now();
        self.reveal_pending();
        self.tick_animations(dt_ms);
        let ticked = Instant::now();

        // Clone the view (Arc) + copy the fb handle so no borrow of the slot is held
        // across the mutable render below.
        let (idx, view, fb) = {
            let slot = self.outputs.get(index).unwrap();
            let target = slot.target.drm().unwrap();
            let idx = if initial { 0 } else { (slot.vblank.front + 1) % target.ring.len() };
            (idx, target.ring[idx].view.clone(), *target.ring[idx].framebuffer.as_ref())
        };

        let frame = self.render_output(index, &view);
        let feedback = self.take_frame_feedback(index);
        let rendered = Instant::now();
        let captured = self.render_capture();

        // The first flip is a modeset, a blocking commit that would wait for the fence inside
        // the ioctl. A capture's GPU work reads apps' buffers after the fence, and a lock
        // surface's buffers are released by Smithay, which knows of no fence.
        let can_fence = !captured
            && !frame.locked
            && self.outputs.get(index).is_some_and(|slot| {
                slot.vblank.first_flip_done && slot.target.drm().is_some_and(|t| t.fences)
            });
        let sealed = if can_fence { self.seal_frame() } else { None };

        // Without a fence, block until the GPU write completes before scanning out. The wait is
        // bounded: an unbounded one would freeze the event loop, and a frozen loop can't ack the
        // session pause, which wedges VT switching and strands the user on a dead display.
        let bounded_wait = wgpu::PollType::Wait { submission_index: None, timeout: Some(GPU_WAIT_TIMEOUT) };
        let poll = match sealed {
            // Never waiting, wgpu still needs a poll to free what finished frames used.
            Some(_) => self.wgpu_state.device.poll(wgpu::PollType::Poll),
            None => self.wgpu_state.device.poll(bounded_wait.clone()),
        };
        let waited = Instant::now();
        if let Err(err) = poll {
            if let Some(slot) = self.outputs.get_mut(index) {
                slot.frame_stats.record_skipped();
            }
            tracing::error!(
                "GPU wait failed ({err:?}) after {GPU_WAIT_TIMEOUT:?}; skipping flip \
                 (loop stays responsive -- Super+Shift+q or a VT switch still work)"
            );
            self.frame_dropped(feedback);
            return;
        }

        let slot = self.outputs.get_mut(index).unwrap();
        let vblank = &mut slot.vblank;
        let target = slot.target.drm_mut().unwrap();
        let (w, h) = target.mode_size;
        let plane = |fence| PlaneState {
            handle: target.surface.plane(),
            config: Some(PlaneConfig {
                src: Rectangle::from_size(Size::from((w as f64, h as f64))),
                dst: Rectangle::from_size(Size::from((w, h))),
                transform: Transform::Normal,
                alpha: 1.0,
                damage_clips: None,
                fb,
                fence,
            }),
        };

        let mut result = if vblank.first_flip_done {
            target.surface.page_flip([plane(sealed.as_ref().map(|s| s.fd()))], true)
        } else {
            target.surface.commit([plane(None)], true)
        };
        let mut fenced = sealed.is_some();
        if fenced && result.is_err() && self.wgpu_state.device.poll(bounded_wait).is_ok() {
            // Only a flip that works without the fence was refused because of it: a VT switch
            // away fails both, and must not turn fences off for good.
            let retried = target.surface.page_flip([plane(None)], true);
            if retried.is_ok()
                && let Err(err) = &result
            {
                tracing::warn!("{}: flip with a fence failed ({err}); this output waits on the CPU now", slot.info.name);
                fenced = false;
            }
            result = retried;
        }
        target.fences &= fenced || sealed.is_none();
        let flipped = match result {
            Ok(()) => {
                if !vblank.first_flip_done {
                    tracing::info!("{}: initial modeset committed; display should be live", slot.info.name);
                }
                vblank.front = idx;
                vblank.first_flip_done = true;
                target.locked_flip = frame.locked;
                true
            }
            Err(err) => {
                tracing::error!("DRM {} failed: {err}", if vblank.first_flip_done { "page-flip" } else { "commit" });
                false
            }
        };
        match flipped {
            true => slot.presentation_in_flight.extend(feedback),
            false => self.frame_dropped(feedback),
        }
        let sample = FrameSample {
            tick: ticked - started,
            render_cpu: rendered - ticked,
            gpu_wait: Some(waited - rendered),
            fenced,
            total: started.elapsed(),
        };
        if let Some(slot) = self.outputs.get_mut(index) {
            slot.frame_stats.record_frame(sample, &self.commit_stats);
        }
        if let Some(sealed) = sealed
            && let Some(name) = self.outputs.get(index).map(|s| s.name().to_string())
        {
            self.watch_frame(name, sealed);
        }
        self.poll_capture();

        self.send_frame_callbacks(index);
        if let Err(err) = self.display_handle.flush_clients() {
            tracing::warn!("failed to flush clients: {err}");
        }
    }

    /// Starts scanout again from a fresh frame: after a VT switch back, the screen coming on,
    /// and resume. The next commit is a modeset, which also re-enables a cleared CRTC.
    pub fn restart_scanout(&mut self) {
        for index in 0..self.outputs.len() {
            self.restart_output(index);
        }
    }

    fn restart_output(&mut self, index: usize) {
        if !self.backend.active() {
            return;
        }
        {
            let Some(drm) = self.backend.drm() else { return };
            let Some(slot) = self.outputs.get_mut(index) else { return };
            let vblank = &mut slot.vblank;
            let Some(target) = slot.target.drm_mut().filter(|t| t.powered && t.connected) else { return };
            vblank.first_flip_done = false;
            vblank.last = None;
            target.locked_flip = false;
            target.rearm_cursor(&drm.device);
        }
        // Nothing else is flipping: the animation clock stopped with it, so its gap is no step.
        let others_live = self.outputs.iter().enumerate().any(|(i, o)| {
            i != index && o.vblank.first_flip_done && o.target.drm().is_some_and(|t| t.powered && t.connected)
        });
        if !others_live {
            self.vblank_clock = None;
        }
        self.render_drm_frame(index, 0.0, true);
    }

    /// After suspend the CRTC may have been reset under us: forget what smithay thinks it is.
    pub fn drm_resume_reset(&mut self) {
        if !self.backend.active() {
            return;
        }
        for slot in self.outputs.iter_mut() {
            let Some(target) = slot.target.drm_mut() else { continue };
            if let Err(err) = target.surface.reset_state() {
                tracing::warn!("resume: could not reset the display state: {err}");
            }
            target.clear_pending = false;
        }
    }

    /// The screen off (the CRTC inactive, or DPMS off on a legacy device) or on again.
    pub fn drm_power(&mut self, index: usize, on: bool) {
        let active = self.backend.active();
        {
            let Some(drm) = self.backend.drm() else { return };
            let Some(slot) = self.outputs.get_mut(index) else { return };
            let vblank = &mut slot.vblank;
            let Some(target) = slot.target.drm_mut() else { return };
            if target.powered == on {
                return;
            }
            target.powered = on;
            if !active {
                return;
            }
            if !on {
                if let Some(cursor) = target.cursor.as_mut() {
                    disarm(&drm.device, target.crtc, cursor);
                }
                target.clear_pending = true;
                target.clear_output(vblank);
                return;
            }
            target.clear_pending = false;
        }
        self.restart_output(index);
    }

    /// Hot reload: re-resolves each output's `[[output]] mode`; it changes at its next frame.
    /// Nested, the window decides the mode and this does nothing.
    pub fn request_output_modes(&mut self) {
        let wanted: Vec<String> = self.outputs.iter().map(|s| self.applied(&s.info).mode).collect();
        for (slot, spec) in self.outputs.iter_mut().zip(wanted) {
            let Some(target) = slot.target.drm_mut() else { continue };
            let Some(mode) = choose_mode(&target.modes, &spec) else { continue };
            let current = target.pending_mode.unwrap_or_else(|| target.surface.pending_mode());
            if mode != current {
                target.pending_mode = Some(mode);
            }
        }
    }

    /// Queues `mode` for output `name` (a client's configuration); nested does nothing, since
    /// the window is the mode.
    pub fn request_mode_for(&mut self, name: &str, mode: OutputMode) {
        let Some(target) = self.outputs.by_name_mut(name).and_then(|s| s.target.drm_mut()) else { return };
        let Some(wanted) = target.modes.iter().copied().find(|m| OutputMode::from(*m) == mode) else { return };
        let current = target.pending_mode.unwrap_or_else(|| target.surface.pending_mode());
        if wanted != current {
            target.pending_mode = Some(wanted);
        }
    }

    /// Returns the old ring, which must outlive the modeset commit that replaces its
    /// buffer on screen.
    fn apply_pending_mode(&mut self, index: usize) -> Option<Vec<ScanoutBuffer>> {
        let drm = self.backend.drm_mut()?;
        let slot = self.outputs.get_mut(index)?;
        let vblank = &mut slot.vblank;
        let target = slot.target.drm_mut()?;
        let mode = target.pending_mode.take()?;
        let (w, h) = mode.size();
        if let Err(err) = target.surface.use_mode(mode) {
            tracing::warn!("output mode {w}x{h} refused: {err}");
            return None;
        }
        let ring = match build_ring(&self.wgpu_state.device, &drm.drm_fd, &mut drm.allocator, &drm.render_mods, w, h) {
            Ok(ring) => ring,
            Err(err) => {
                tracing::warn!("no scanout ring for {w}x{h} ({err}); keeping the current mode");
                let _ = target.surface.use_mode(target.surface.current_mode());
                return None;
            }
        };
        let retired = std::mem::replace(&mut target.ring, ring);
        target.mode_size = (w as i32, h as i32);
        vblank.front = 0;
        vblank.first_flip_done = false;
        vblank.last = None;
        let name = slot.info.name.clone();
        self.resize_output(&name, w as u32, h as u32);
        self.set_output_mode(&name, OutputMode::from(mode));
        Some(retired)
    }

    /// Records output `index`'s vblank interval; returns the animation step, which is
    /// shared by every output.
    pub fn vblank_dt_ms(&mut self, index: usize, now: Option<Duration>) -> f32 {
        if let Some(slot) = self.outputs.get_mut(index)
            && let Some(now) = now
        {
            if let Some(last) = slot.vblank.last {
                slot.frame_stats.record_interval(now.saturating_sub(last).as_secs_f32() * 1000.0);
            }
            slot.vblank.last = Some(now);
        }
        let now = now.unwrap_or_else(|| Duration::from(smithay::utils::Clock::<smithay::utils::Monotonic>::new().now()));
        let dt = match self.vblank_clock {
            Some(last) => now.saturating_sub(last).as_secs_f32() * 1000.0,
            None => 0.0,
        };
        self.vblank_clock = Some(now);
        dt
    }

    /// A udev change on the card: new monitors join, unplugged ones leave. The last output is
    /// never removed: unplugged, it pauses until a monitor comes back.
    pub fn handle_connector_hotplug(&mut self) {
        if !self.backend.active() {
            return;
        }
        let Some(drm) = self.backend.drm() else { return };
        let plugged = match connected_connectors(&drm.device) {
            Ok(plugged) => plugged,
            Err(err) => return tracing::warn!("hotplug: cannot read the connectors: {err}"),
        };
        let is_plugged = |c: connector::Handle| plugged.iter().any(|p| p.conn.handle() == c);
        let mut changed = false;
        for slot in self.outputs.iter_mut() {
            let name = slot.info.name.clone();
            let Some(target) = slot.target.drm_mut() else { continue };
            match (is_plugged(target.connector), target.connected) {
                (false, true) => {
                    tracing::warn!("output {name} disconnected");
                    target.connected = false;
                    changed = true;
                }
                // The monitor may be another one: built afresh below, from its own EDID and modes.
                (true, false) => {
                    tracing::info!("output {name} reconnected");
                    slot.target = OutputTarget::Headless;
                    changed = true;
                }
                _ => {}
            }
        }
        if let Some(parked) = self.outputs.parked.as_ref()
            && let Some(target) = parked.target.drm()
            && !is_plugged(target.connector)
        {
            tracing::warn!("parked output {} disconnected", parked.info.name);
            self.outputs.parked = None;
        }
        self.outputs.disabled.retain(|d| {
            let gone = d.target.drm().is_some_and(|t| !is_plugged(t.connector));
            if gone {
                tracing::warn!("disabled output {} disconnected", d.info.name);
            }
            !gone
        });
        let parked = self.outputs.parked.as_ref().and_then(|p| p.target.drm());
        let disabled = self.outputs.disabled.iter().filter_map(|p| p.target.drm());
        let held: Vec<&DrmTarget> = self.outputs.iter().filter_map(|s| s.target.drm()).chain(parked).chain(disabled).collect();
        let owned: Vec<connector::Handle> = held.iter().map(|t| t.connector).collect();
        let used: Vec<crtc::Handle> = held.iter().map(|t| t.crtc).collect();
        let fresh: Vec<Plugged> = plugged.into_iter().filter(|p| !owned.contains(&p.conn.handle())).collect();
        let picked = pick_outputs(&drm.device, fresh, &used, &self.config, false);

        let device = self.wgpu_state.device.clone();
        for picked in picked {
            let Some(drm) = self.backend.drm_mut() else { return };
            let built = scanout_target(&mut drm.device, &drm.drm_fd, &mut drm.allocator, &drm.render_mods, &device, &picked);
            let target = match built {
                Ok(target) => target,
                Err(err) => {
                    tracing::warn!("{} stays dark: {err}", picked.info.name);
                    continue;
                }
            };
            let (w, h) = target.mode_size;
            let new = NewOutput { info: picked.info, target: OutputTarget::Drm(Box::new(target)), target_size: (w as u32, h as u32) };
            if !picked.enabled {
                tracing::info!("output {} connected, disabled", new.info.name);
                self.hold_disabled(new);
                changed = true;
                continue;
            }
            tracing::info!("output {} connected", new.info.name);
            let name = self.add_output(new);
            let index = self.outputs.iter().position(|s| s.name() == name && s.target.drm().is_some());
            if let Some(index) = index {
                self.drm_rejoin(index);
            }
            changed = true;
        }

        let dead = |s: &crate::outputs::OutputSlot| match &s.target {
            OutputTarget::Drm(target) => !target.connected,
            _ => true,
        };
        while self.outputs.len() > 1 {
            let Some(index) = self.outputs.iter().position(dead) else { break };
            if let Err(err) = self.detach_output_at(index) {
                tracing::warn!("hotplug: {err}");
                break;
            }
        }
        if changed {
            self.outputs_changed();
        }
    }

    /// The panel leaves the layout: its cursor plane emptied and its CRTC off. False when a flip
    /// was in flight and the CRTC is still on.
    pub(crate) fn park_drm(&self, target: &mut DrmTarget) -> bool {
        let Some(drm) = self.backend.drm() else { return true };
        target.locked_flip = false;
        target.powered = false;
        if !self.backend.active() {
            return true;
        }
        if let Some(cursor) = target.cursor.as_mut() {
            disarm(&drm.device, target.crtc, cursor);
        }
        match target.surface.clear() {
            Ok(()) => true,
            Err(err) => {
                tracing::debug!("parking: the display stays on until its flip lands: {err}");
                false
            }
        }
    }

    /// Output `index` joined or came back: a modeset of its own, unless the screen is off.
    pub(crate) fn drm_rejoin(&mut self, index: usize) {
        let Some(slot) = self.outputs.get_mut(index) else { return };
        let on = slot.power.on;
        if let Some(target) = slot.target.drm_mut() {
            target.powered = false;
            target.clear_pending = false;
        }
        if on {
            self.drm_power(index, true);
        }
    }

    pub fn change_vt(&mut self, vt: i32) {
        match self.backend.drm_mut() {
            Some(drm) => {
                if let Err(err) = drm.session.change_vt(vt) {
                    tracing::warn!("change_vt({vt}) failed: {err}");
                }
            }
            None => tracing::warn!("change_vt is only available on the DRM backend"),
        }
    }

    pub fn move_hw_cursor(&self) {
        let Some(drm) = self.backend.drm() else { return };
        let Some(slot) = self.outputs.at(self.pointer_location) else { return };
        if let Some(target) = slot.target.drm()
            && let Some(cursor) = &target.cursor
            && cursor.armed
        {
            // The plane is placed in the output's pixels; the pointer is logical.
            let local = slot.local(self.pointer_location);
            let x = (local.x * slot.scale) as i32 - cursor.hotspot.0;
            let y = (local.y * slot.scale) as i32 - cursor.hotspot.1;
            #[allow(deprecated)]
            let _ = drm.device.move_cursor(target.crtc, (x, y));
        }
    }

    /// Puts `image` on the cursor plane of the output under the pointer, or clears it; false
    /// when the image must be drawn as a HUD quad instead (always, nested).
    pub fn show_hw_cursor(&mut self, image: Option<&CursorImage>) -> bool {
        let fill = crate::familiar::night_light::tint_srgb8([255; 3], self.wgpu_state.night_light);
        let active = self.backend.active();
        let Some(drm) = self.backend.drm() else { return false };
        let Some(index) = self.outputs.index_at(self.pointer_location) else { return false };
        // One pointer: the plane follows it to the output it is on.
        for (i, slot) in self.outputs.iter_mut().enumerate() {
            if i == index || !active {
                continue;
            }
            if let Some(target) = slot.target.drm_mut()
                && let Some(cursor) = target.cursor.as_mut().filter(|c| c.armed)
            {
                disarm(&drm.device, target.crtc, cursor);
            }
        }
        // The plane is not turned with the frame: on a turned output the cursor is drawn in it.
        let upright = self.outputs.get(index).is_some_and(|s| s.transform == Transform::Normal);
        let Some(target) = self.outputs.get_mut(index).and_then(|s| s.target.drm_mut()) else { return false };
        if !active || !target.powered {
            return true;
        }
        if !upright {
            if let Some(cursor) = target.cursor.as_mut() {
                disarm(&drm.device, target.crtc, cursor);
            }
            return false;
        }
        let crtc = target.crtc;
        let Some(cursor) = target.cursor.as_mut().filter(|c| !c.refused) else { return false };
        let Some(image) = image else {
            disarm(&drm.device, crtc, cursor);
            return true;
        };
        let fits = image.size.0 <= cursor.plane.0 && image.size.1 <= cursor.plane.1;
        let Some(pixels) = image.pixels.bytes().filter(|_| fits) else {
            disarm(&drm.device, crtc, cursor);
            return false;
        };
        let content = (image.key.clone(), fill);
        if cursor.armed && cursor.shown.as_ref() == Some(&content) {
            return true;
        }
        let back = 1 - cursor.front;
        let pitch = cursor.buffers[back].pitch() as usize;
        let mapped = match drm.device.map_dumb_buffer(&mut cursor.buffers[back]) {
            Ok(mut map) => {
                write_cursor(&mut map, pitch, pixels, image.size, fill);
                Ok(())
            }
            Err(err) => Err(err),
        };
        if let Err(err) = mapped {
            tracing::warn!("cannot map the cursor buffer ({err}); drawing the cursor in the HUD");
            cursor.refused = true;
            disarm(&drm.device, crtc, cursor);
            return false;
        }
        #[allow(deprecated)]
        if let Err(err) = drm.device.set_cursor2(crtc, Some(&cursor.buffers[back]), image.hotspot) {
            tracing::warn!("the cursor plane refused an image ({err}); drawing the cursor in the HUD");
            cursor.refused = true;
            disarm(&drm.device, crtc, cursor);
            return false;
        }
        cursor.front = back;
        cursor.hotspot = image.hotspot;
        cursor.shown = Some(content);
        cursor.armed = true;
        self.move_hw_cursor();
        true
    }
}

#[allow(deprecated)]
fn disarm(device: &DrmDevice, crtc: crtc::Handle, cursor: &mut HwCursor) {
    if cursor.armed {
        let _ = device.set_cursor2(crtc, None::<&DumbBuffer>, (0, 0));
        cursor.armed = false;
        cursor.shown = None;
    }
}

/// Copies premultiplied ARGB rows into the plane's buffer, tinted for night light, since the
/// plane bypasses the composite.
fn write_cursor(map: &mut [u8], pitch: usize, pixels: &[u8], (w, h): (u32, u32), fill: [u8; 3]) {
    map.fill(0);
    let tint = [fill[2] as u32, fill[1] as u32, fill[0] as u32];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let src = (y * w as usize + x) * 4;
            let dst = y * pitch + x * 4;
            if src + 4 > pixels.len() || dst + 4 > map.len() {
                return;
            }
            for c in 0..3 {
                map[dst + c] = (pixels[src + c] as u32 * tint[c] / 255) as u8;
            }
            map[dst + 3] = pixels[src + 3];
        }
    }
}

impl DrmBackend {
    /// False while switched away: nothing of the session is on screen.
    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl DrmTarget {
    fn clear_output(&mut self, vblank: &mut crate::outputs::Vblank) {
        match self.surface.clear() {
            Ok(()) => {
                self.clear_pending = false;
                vblank.first_flip_done = false;
            }
            Err(err) => tracing::debug!("output off deferred to the next vblank: {err}"),
        }
    }

    #[allow(deprecated)]
    fn rearm_cursor(&self, device: &DrmDevice) {
        if let Some(cursor) = &self.cursor
            && cursor.armed
            && let Err(err) = device.set_cursor2(self.crtc, Some(&cursor.buffers[cursor.front]), cursor.hotspot)
        {
            tracing::warn!("failed to re-arm hardware cursor after VT switch: {err}");
        }
    }
}

/// A connector's surface on its CRTC, its scanout ring and its cursor plane's buffers.
fn scanout_target(
    drm: &mut DrmDevice,
    drm_fd: &DrmDeviceFd,
    allocator: &mut GbmAllocator<DrmDeviceFd>,
    render_mods: &[Modifier],
    device: &wgpu::Device,
    picked: &PickedOutput,
) -> Result<DrmTarget, String> {
    let (w, h) = picked.mode.size();
    let surface = drm
        .create_surface(picked.crtc, picked.mode, &[picked.connector])
        .map_err(|e| format!("create_surface: {e}"))?;
    let fences = !surface.is_legacy() && takes_fence(drm, surface.plane());
    let ring = build_ring(device, drm_fd, allocator, render_mods, w, h)?;
    tracing::info!("{}: allocated {} scanout buffers", picked.info.name, ring.len());
    Ok(DrmTarget {
        surface,
        connector: picked.connector,
        modes: picked.modes.clone(),
        pending_mode: None,
        crtc: picked.crtc,
        ring,
        mode_size: (w as i32, h as i32),
        connected: true,
        powered: true,
        clear_pending: false,
        cursor: init_cursor(drm),
        locked_flip: false,
        fences,
    })
}

fn takes_fence(drm: &DrmDevice, plane: plane::Handle) -> bool {
    let Ok(props) = drm.get_properties(plane) else { return false };
    let (ids, _) = props.as_props_and_values();
    ids.iter().any(|id| drm.get_property(*id).is_ok_and(|p| p.name().to_str() == Ok("IN_FENCE_FD")))
}

fn init_cursor(device: &DrmDevice) -> Option<HwCursor> {
    let size = device.cursor_size();
    let (w, h) = (size.w.max(1), size.h.max(1));
    let make = || match device.create_dumb_buffer((w, h), DrmFourcc::Argb8888, 32) {
        Ok(b) => Some(b),
        Err(err) => {
            tracing::warn!("no hardware cursor (create_dumb_buffer failed: {err}); drawing the cursor in the HUD");
            None
        }
    };
    let buffers = [make()?, make()?];
    tracing::info!("hardware cursor plane {w}x{h}");
    Some(HwCursor { buffers, plane: (w, h), front: 0, hotspot: (0, 0), shown: None, armed: false, refused: false })
}

struct PickedOutput {
    connector: connector::Handle,
    crtc: crtc::Handle,
    mode: Mode,
    modes: Vec<Mode>,
    info: OutputInfo,
    /// False: `[[output]] enabled = false`; it gets a target, kept dark, to turn on later.
    enabled: bool,
}

/// A connected connector with modes, and the CRTCs that could drive it.
struct Plugged {
    conn: connector::Info,
    name: String,
    modes: Vec<Mode>,
    crtcs: Vec<crtc::Handle>,
}

fn connected_connectors(drm: &DrmDevice) -> Result<Vec<Plugged>, String> {
    let res = drm
        .resource_handles()
        .map_err(|e| format!("resource_handles: {e}"))?;
    let mut connected = Vec::new();
    for conn_handle in res.connectors() {
        // Forced: a probe is what notices a monitor plugged in since the last one.
        let Ok(conn) = drm.get_connector(*conn_handle, true) else {
            continue;
        };
        if conn.state() != connector::State::Connected {
            continue;
        }
        let name = connector_name(&conn);
        let modes = conn.modes().to_vec();
        if modes.is_empty() {
            continue;
        }
        let crtcs: Vec<crtc::Handle> = conn
            .encoders()
            .iter()
            .filter_map(|e| drm.get_encoder(*e).ok())
            .flat_map(|enc| res.filter_crtcs(enc.possible_crtcs()))
            .collect();
        connected.push(Plugged { conn, name, modes, crtcs });
    }
    Ok(connected)
}

/// Gives each of `plugged`, the enabled ones first and otherwise in order, a CRTC that neither
/// an earlier one nor `used` has, and its entry's mode. `keep_one`: when every one is disabled,
/// the first runs anyway, so there is a screen.
fn pick_outputs(
    drm: &DrmDevice,
    plugged: Vec<Plugged>,
    used: &[crtc::Handle],
    config: &SpatilConfig,
    keep_one: bool,
) -> Vec<PickedOutput> {
    let described: Vec<(Plugged, OutputInfo)> = plugged
        .into_iter()
        .map(|p| {
            let info = describe_connector(drm, &p.conn, p.name.clone(), &p.modes, p.modes[0]);
            (p, info)
        })
        .collect();
    let enabled = |info: &OutputInfo| config.output_for(&crate::output_config::monitor_of(info)).is_none_or(|e| e.enabled);
    let (mut wanted, off): (Vec<_>, Vec<_>) = described.into_iter().partition(|(_, info)| enabled(info));
    let mut wanted: Vec<(Plugged, OutputInfo, bool)> = wanted.drain(..).map(|(p, i)| (p, i, true)).collect();
    let mut off = off.into_iter();
    if keep_one && wanted.is_empty() && let Some((plugged, info)) = off.next() {
        tracing::warn!("every connected screen is disabled; {} runs anyway", info.name);
        wanted.push((plugged, info, true));
    }
    for (plugged, info) in off {
        tracing::info!("{} stays dark: [[output]] enabled = false", info.name);
        wanted.push((plugged, info, false));
    }
    let possible: Vec<Vec<crtc::Handle>> =
        wanted.iter().map(|(p, _, _)| p.crtcs.iter().copied().filter(|c| !used.contains(c)).collect()).collect();
    let assigned = crate::outputs::assign_crtcs(&possible);
    let mut picked = Vec::new();
    for ((Plugged { conn, name, modes, .. }, mut info, enabled), crtc) in wanted.into_iter().zip(assigned) {
        let Some(crtc) = crtc else {
            tracing::warn!("{name} is connected but every CRTC that can drive it is taken");
            continue;
        };
        let spec = crate::output_config::Applied::of(config.output_for(&crate::output_config::monitor_of(&info))).mode;
        let Some(mode) = choose_mode(&modes, &spec) else {
            continue;
        };
        if enabled {
            tracing::info!("selected connector {name}");
        }
        info.current = OutputMode::from(mode);
        picked.push(PickedOutput { connector: conn.handle(), crtc, mode, modes, info, enabled });
    }
    picked
}

/// Every enabled connected connector that can get a CRTC no earlier one took. First (the
/// primary) is `[outputs] primary` when it names one, else the laptop's panel.
fn usable_outputs(drm: &DrmDevice, config: &SpatilConfig) -> Result<Vec<PickedOutput>, String> {
    let want = config.primary_connector();
    let mut connected = connected_connectors(drm)?;
    connected.sort_by_key(|p| !crate::outputs::is_internal(&p.name));
    if let Some(want) = want {
        match connected.iter().position(|p| p.name.eq_ignore_ascii_case(want)) {
            Some(i) => {
                let wanted = connected.remove(i);
                connected.insert(0, wanted);
            }
            None => tracing::warn!("[outputs] primary {want:?} is not connected; the panel, else the first screen, is primary"),
        }
    }
    let usable = pick_outputs(drm, connected, &[], config, true);
    if usable.is_empty() {
        return Err("no connected connector with a usable CRTC found".into());
    }
    Ok(usable)
}

fn connector_name(conn: &connector::Info) -> String {
    format!("{}-{}", conn.interface().as_str(), conn.interface_id())
}

fn choose_mode(modes: &[Mode], spec: &str) -> Option<Mode> {
    let candidates: Vec<ModeCandidate> = modes
        .iter()
        .map(|m| {
            let (width, height) = m.size();
            ModeCandidate {
                width,
                height,
                refresh_mhz: OutputMode::from(*m).refresh as u32,
                preferred: m.mode_type().contains(ModeTypeFlags::PREFERRED),
            }
        })
        .collect();
    let request = (spec != "auto").then(|| parse_mode_spec(spec)).flatten();
    if spec != "auto" && request.is_none() {
        tracing::warn!("[[output]] mode {spec:?} is not \"auto\", \"WxH\" or \"WxH@Hz\"; using the preferred mode");
    }
    select_mode(&candidates, request).map(|i| modes[i])
}

fn describe_connector(drm: &DrmDevice, conn: &connector::Info, name: String, modes: &[Mode], current: Mode) -> OutputInfo {
    let identity = read_edid(drm, conn.handle())
        .and_then(|blob| EdidIdentity::parse(&blob))
        .unwrap_or_else(|| {
            tracing::warn!("{name}: no readable EDID; make and model unknown");
            EdidIdentity::default()
        });
    let size_mm = conn.size().map_or((0, 0), |(w, h)| (w as i32, h as i32));
    let subpixel = match conn.subpixel() {
        connector::SubPixel::HorizontalRgb => Subpixel::HorizontalRgb,
        connector::SubPixel::HorizontalBgr => Subpixel::HorizontalBgr,
        connector::SubPixel::VerticalRgb => Subpixel::VerticalRgb,
        connector::SubPixel::VerticalBgr => Subpixel::VerticalBgr,
        connector::SubPixel::None => Subpixel::None,
        _ => Subpixel::Unknown,
    };
    let preferred = modes
        .iter()
        .find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED))
        .map(|m| OutputMode::from(*m));
    OutputInfo {
        name,
        make: identity.make.unwrap_or_else(|| "Unknown".into()),
        model: identity.model.unwrap_or_else(|| "Unknown".into()),
        serial: identity.serial,
        size_mm,
        subpixel,
        modes: modes.iter().map(|m| OutputMode::from(*m)).collect(),
        current: OutputMode::from(current),
        preferred,
    }
}

fn read_edid(drm: &DrmDevice, conn: connector::Handle) -> Option<Vec<u8>> {
    let props = drm.get_properties(conn).ok()?;
    let (handles, values) = props.as_props_and_values();
    handles.iter().zip(values).find_map(|(handle, value)| {
        let info = drm.get_property(*handle).ok()?;
        if info.name().to_str().ok()? != "EDID" {
            return None;
        }
        let blob = info.value_type().convert_value(*value).as_blob()?;
        drm.get_property_blob(blob).ok()
    })
}

fn fmt_dev_t(dev: u64) -> String {
    format!("{}:{}", (dev >> 8) & 0xfff, dev & 0xff | ((dev >> 12) & !0xff))
}

fn pick_adapter(instance: &wgpu::Instance, render_dev: Option<u64>) -> Result<wgpu::Adapter, String> {
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
    if adapters.is_empty() {
        return Err("no Vulkan adapter available".into());
    }
    let Some(target) = render_dev else {
        tracing::warn!("KMS device exposes no render node; using the first Vulkan adapter");
        return Ok(adapters.into_iter().next().unwrap());
    };
    if let Some(adapter) = adapters
        .iter()
        .find(|a| renderer::query_render_node_dev_t(a) == Some(target))
    {
        return Ok(adapter.clone());
    }

    // Rendering on a GPU that doesn't drive the display is a cross-GPU (PRIME) setup:
    // the two GPUs share no renderable modifier, so allocation fails or worse, the
    // render silently hangs. Refuse with something actionable instead currently only single-GPU
    let available = adapters
        .iter()
        .map(|a| {
            let node = renderer::query_render_node_dev_t(a)
                .map_or_else(|| "unknown".to_string(), fmt_dev_t);
            format!("{} (render node {node})", a.get_info().name)
        })
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "no Vulkan adapter drives this display: the KMS device's render node is {}, but the \
         only Vulkan adapters are [{available}]. Spatil renders and scans out on one GPU, so \
         install the Vulkan driver for the GPU that owns the display (Intel: `vulkan-intel`, \
         AMD: `vulkan-radeon`), or plug the screen into a GPU you can render on.",
        fmt_dev_t(target)
    ))
}

/// Builds the scanout ring, trying each renderable modifier in turn: a modifier can be
/// advertised yet still be unusable end-to-end (GBM may refuse to allocate it, or the
/// driver may reject the imported layout), and that only shows up when we try. Tiled
/// first, `Linear` last, Linear scans out correctly but is the slow path.
fn build_ring(
    device: &wgpu::Device,
    drm_fd: &DrmDeviceFd,
    allocator: &mut GbmAllocator<DrmDeviceFd>,
    modifiers: &[Modifier],
    width: u16,
    height: u16,
) -> Result<Vec<ScanoutBuffer>, String> {
    let mut candidates: Vec<Modifier> = modifiers
        .iter()
        .copied()
        .filter(|m| *m != Modifier::Linear)
        .collect();
    if modifiers.contains(&Modifier::Linear) {
        candidates.push(Modifier::Linear);
    }

    let mut last_err = "no candidate modifiers".to_string();
    for modifier in candidates {
        match try_build_ring(device, drm_fd, allocator, modifier, width, height) {
            Ok(ring) => {
                tracing::info!("scanout modifier: {modifier:?}");
                return Ok(ring);
            }
            Err(err) => {
                tracing::warn!("scanout modifier {modifier:?} unusable: {err}");
                last_err = err;
            }
        }
    }
    Err(format!("no usable scanout modifier ({last_err})"))
}

fn try_build_ring(
    device: &wgpu::Device,
    drm_fd: &DrmDeviceFd,
    allocator: &mut GbmAllocator<DrmDeviceFd>,
    modifier: Modifier,
    width: u16,
    height: u16,
) -> Result<Vec<ScanoutBuffer>, String> {
    let mut ring = Vec::with_capacity(RING_LEN);
    for i in 0..RING_LEN {
        let bo = allocator
            .create_buffer_with_flags(
                width as u32,
                height as u32,
                Fourcc::Xrgb8888,
                &[modifier],
                GbmBufferFlags::SCANOUT | GbmBufferFlags::RENDERING,
            )
            .map_err(|e| format!("alloc: {e}"))?;
        let dmabuf = bo.export().map_err(|e| format!("export: {e}"))?;
        let chosen = dmabuf.format().modifier;
        // smithay silently falls back to an implicit modifier when allocation fails and
        // the list holds Linear/Invalid; an unknown layout must never reach the GPU
        if chosen != modifier {
            return Err(format!("GBM returned {chosen:?}, not the requested {modifier:?}"));
        }
        if i == 0 {
            tracing::info!(
                ?modifier,
                stride = dmabuf.strides().next().unwrap_or(0),
                offset = dmabuf.offsets().next().unwrap_or(0),
                planes = dmabuf.num_planes(),
                "probing scanout modifier"
            );
        }
        // texture_from_dmabuf_fd imports a single fd, so compressed/CCS modifiers
        // (which carry an auxiliary plane) can't be imported.
        if dmabuf.num_planes() != 1 {
            return Err(format!("{} planes; only single-plane is importable", dmabuf.num_planes()));
        }
        let texture = import_scanout_texture(device, &dmabuf, width as u32, height as u32)
            .map_err(|e| format!("wgpu import: {e}"))?;
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let framebuffer = framebuffer_from_bo(drm_fd, &bo, true)
            .map_err(|e| format!("framebuffer_from_bo: {e}"))?;
        ring.push(ScanoutBuffer {
            _bo: bo,
            view,
            framebuffer,
        });
    }
    Ok(ring)
}

/// Imports a GBM scanout dmabuf as a wgpu `RENDER_ATTACHMENT`, the inverse usage of
/// `WgpuState::import_dmabuf`, sampled client buffers
fn import_scanout_texture(
    device: &wgpu::Device,
    dmabuf: &Dmabuf,
    width: u32,
    height: u32,
) -> Result<wgpu::Texture, String> {
    let fd = dmabuf
        .handles()
        .next()
        .ok_or_else(|| "dmabuf has no plane fd".to_string())?
        .try_clone_to_owned()
        .map_err(|e| format!("dup dmabuf fd: {e}"))?;
    let stride = u64::from(dmabuf.strides().next().unwrap_or(0));
    let offset = u64::from(dmabuf.offsets().next().unwrap_or(0));
    let modifier: u64 = dmabuf.format().modifier.into();

    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let hal_desc = wgpu_hal::TextureDescriptor {
        label: Some("scanout render target"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8UnormSrgb,
        usage: wgpu::TextureUses::COLOR_TARGET,
        memory_flags: wgpu_hal::MemoryFlags::empty(),
        view_formats: vec![],
    };
    // SAFETY: instance is Backends::VULKAN so the HAL downcast is correct; `fd` is a
    // freshly dup'd OwnedFd whose ownership transfers to Vulkan on success;
    // modifier/stride/offset are the GBM-chosen plane layout from the export.
    let hal_texture = unsafe {
        let hal_device = device
            .as_hal::<wgpu_hal::api::Vulkan>()
            .ok_or_else(|| "device is not Vulkan-backed".to_string())?;
        hal_device
            .texture_from_dmabuf_fd(fd, &hal_desc, modifier, stride, offset)
            .map_err(|e| format!("texture_from_dmabuf_fd: {e:?}"))?
    };
    let desc = wgpu::TextureDescriptor {
        label: Some("scanout render target"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    };
    // SAFETY: hal_texture was created from this device and matches `desc`. It is
    // fresh scanout memory we Clear before the first flip, so UNINITIALIZED is
    // correct (wgpu transitions it from UNDEFINED on first use).
    let texture = unsafe {
        device.create_texture_from_hal::<wgpu_hal::api::Vulkan>(
            hal_texture,
            &desc,
            wgpu::TextureUses::UNINITIALIZED,
        )
    };
    Ok(texture)
}
