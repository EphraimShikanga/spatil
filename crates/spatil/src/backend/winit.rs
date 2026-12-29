use std::sync::Arc;
use std::time::Instant;

use smithay::reexports::calloop::EventLoop as CalloopEventLoop;
use smithay::reexports::wayland_server::DisplayHandle;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Window, WindowId};
use spatil_config::SpatilConfig;

use crate::backend::{self, OutputTarget};
use crate::frame_stats::FrameSample;
use crate::output::OutputInfo;
use crate::outputs::{NewOutput, OutputRequest, OutputSpec, nested_name, parse_output_specs};
use crate::renderer::WgpuState;
use crate::state::SpatilState;

struct SpatilApp {
    state: Option<SpatilState>,
    /// The first window's instance and adapter, for later windows' swapchains.
    gpu: Option<(wgpu::Instance, wgpu::Adapter)>,
    /// The windows the host pointer is over.
    hovered: std::collections::HashSet<WindowId>,
    /// Removed outputs' windows, dropped once winit has finished this round of events: a
    /// window dropped while a host configure for it is still queued panics inside winit.
    retired: Vec<NestedTarget>,
    display_handle: DisplayHandle,
    calloop: CalloopEventLoop<'static, SpatilState>,
    config: SpatilConfig,
    _config_watcher: Option<notify::RecommendedWatcher>,
    socket_name: String,
}

/// A nested output: a host window and its swapchain, which the backend acquires and presents.
pub struct NestedTarget {
    pub window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    needs_reconfigure: bool,
    /// The screen is off and its black frame has been presented.
    dark_shown: bool,
}

impl SpatilState {
    fn nested_slot(&self, id: WindowId) -> Option<usize> {
        self.outputs.iter().position(|s| s.target.nested().is_some_and(|t| t.window.id() == id))
    }

    /// The lowest window number no output uses.
    fn next_nested_name(&self) -> String {
        (1..).map(nested_name).find(|name| !self.outputs.known(name)).unwrap()
    }
}

/// `SPATIL_NESTED_OUTPUTS`, else `[debug] nested_outputs`.
fn nested_specs(config: &SpatilConfig) -> Vec<OutputSpec> {
    let list = std::env::var("SPATIL_NESTED_OUTPUTS").unwrap_or_else(|_| config.debug.nested_outputs.clone());
    let (specs, errors) = parse_output_specs(&list);
    for err in errors {
        tracing::warn!("nested_outputs: {err}; skipped");
    }
    specs
}

fn open_window(event_loop: &ActiveEventLoop, name: &str, spec: Option<OutputSpec>) -> Result<Arc<Window>, String> {
    // The app id lets the host compositor's window rules find the nested window; extra
    // outputs get their own so a rule can float them instead of filling the screen.
    let (app_id, title) = match name {
        "nested" => ("spatil-nested", "Spatil Compositor".to_string()),
        _ => ("spatil-nested-output", format!("Spatil ({name})")),
    };
    let mut attributes = WindowAttributesExtWayland::with_name(Window::default_attributes(), app_id, "").with_title(title);
    if let Some(spec) = spec {
        attributes = attributes.with_inner_size(winit::dpi::PhysicalSize::new(spec.width, spec.height));
    }
    let window = Arc::new(event_loop.create_window(attributes).map_err(|e| e.to_string())?);
    // Spatil draws the cursor itself, so the host's must not show over it.
    window.set_cursor_visible(false);
    Ok(window)
}

impl NestedTarget {
    /// One black frame: what a parked window shows.
    pub fn show_black(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            _ => return,
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let depth = spatil_hud::render::gpu::create_depth_view(device, self.surface_config.width, self.surface_config.height);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("parked") });
        drop(spatil_hud::render::gpu::begin_pass(&mut encoder, "parked", &view, &depth, [0.0, 0.0, 0.0, 1.0]));
        queue.submit([encoder.finish()]);
        queue.present(frame);
    }
}

impl SpatilState {
    /// A nested output came back: the window may have been resized meanwhile.
    pub(crate) fn nested_rejoin(&mut self, index: usize) {
        let device = self.wgpu_state.device.clone();
        let Some(slot) = self.outputs.get_mut(index) else { return };
        let name = slot.info.name.clone();
        let Some(target) = slot.target.nested_mut() else { return };
        target.dark_shown = false;
        let size = target.window.inner_size();
        let resized = (size.width.max(1), size.height.max(1)) != (target.surface_config.width, target.surface_config.height);
        if resized {
            target.surface_config.width = size.width.max(1);
            target.surface_config.height = size.height.max(1);
            target.surface.configure(&device, &target.surface_config);
        }
        target.window.request_redraw();
        if resized {
            self.resize_output(&name, size.width, size.height);
            self.outputs.relayout();
        }
    }
}

fn nested_target(window: Arc<Window>, surface: wgpu::Surface<'static>, surface_config: wgpu::SurfaceConfiguration) -> NestedTarget {
    NestedTarget { window, surface, surface_config, needs_reconfigure: false, dark_shown: false }
}

impl SpatilApp {
    /// One more window as an output, right of the others.
    fn add_window(&mut self, event_loop: &ActiveEventLoop, spec: OutputSpec) {
        let (Some(state), Some((instance, adapter))) = (self.state.as_mut(), self.gpu.as_ref()) else { return };
        let name = state.next_nested_name();
        let made = open_window(event_loop, &name, Some(spec))
            .and_then(|window| Ok((window.clone(), state.wgpu_state.nested_surface(instance, adapter, window)?)));
        let (window, (surface, surface_config)) = match made {
            Ok(made) => made,
            Err(err) => return tracing::warn!("cannot open a window for {name}: {err}"),
        };
        let mut info = nested_output(&window);
        info.name = name.clone();
        let render_size = (surface_config.width, surface_config.height);
        state.add_output(NewOutput {
            info,
            target: OutputTarget::Nested(nested_target(window.clone(), surface, surface_config)),
            target_size: render_size,
        });
        note_scale(state, &name, spec);
        window.request_redraw();
    }

    fn retire(&mut self, target: OutputTarget) {
        if let OutputTarget::Nested(target) = target {
            self.retired.push(target);
        }
    }

    /// What IPC asked for since the last dispatch.
    fn serve_output_requests(&mut self, event_loop: &ActiveEventLoop) {
        let requests = match self.state.as_mut() {
            Some(state) => std::mem::take(&mut state.outputs.requests),
            None => return,
        };
        if requests.is_empty() {
            return;
        }
        for request in requests {
            match request {
                OutputRequest::Add(spec) => self.add_window(event_loop, spec),
                OutputRequest::Remove(name) => {
                    let Some(state) = self.state.as_mut() else { continue };
                    match state.detach_output(&name) {
                        Ok(slot) => self.retire(slot.target),
                        Err(err) => tracing::warn!("debug_output_remove: {err}"),
                    }
                }
            }
        }
        if let Some(state) = self.state.as_mut() {
            state.outputs_changed();
        }
    }
}

fn is_input(event: &WindowEvent) -> bool {
    matches!(
        event,
        WindowEvent::KeyboardInput { .. }
            | WindowEvent::CursorMoved { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::Touch(_)
    )
}

fn note_scale(state: &mut SpatilState, name: &str, spec: OutputSpec) {
    state.set_output_scale(name, spec.scale);
    state.outputs_rearranged();
}

impl ApplicationHandler for SpatilApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_none() {
            let specs = nested_specs(&self.config);
            let window = open_window(event_loop, "nested", specs.first().copied()).unwrap();

            let (wgpu_state, swapchain) = pollster::block_on(WgpuState::new_winit(window.clone(), &self.config));
            backend::export_socket(&self.socket_name);
            let (surface, surface_config) = (swapchain.surface, swapchain.config);
            self.gpu = Some((swapchain.instance, swapchain.adapter));

            let info = nested_output(&window);
            let render_size = (surface_config.width, surface_config.height);
            let mut state = SpatilState::new(
                self.display_handle.clone(),
                self.calloop.handle(),
                self.calloop.get_signal(),
                wgpu_state,
                self.config.clone(),
            );
            state.add_output(NewOutput {
                info,
                target: OutputTarget::Nested(nested_target(window, surface, surface_config)),
                target_size: render_size,
            });
            if let Some(&spec) = specs.first() {
                note_scale(&mut state, "nested", spec);
            }
            state.begin_session();
            state.start_borrowing();
            self.state = Some(state);
            for &spec in specs.iter().skip(1) {
                self.add_window(event_loop, spec);
            }
            if let Some(state) = self.state.as_mut() {
                state.apply_enabled();
                state.outputs_settled();
            }
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        self.retired.clear();
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device: DeviceId, event: DeviceEvent) {
        // The host's raw mouse delta: what relative-pointer clients see, nested.
        if let (Some(state), DeviceEvent::MouseMotion { delta }) = (&mut self.state, event) {
            if state.in_background() {
                return;
            }
            let utime = Instant::now().duration_since(state.start_time).as_micros() as u64;
            match state.travel.host_locked() {
                true => state.dispatch_pointer_motion_relative(delta.into(), delta.into(), utime),
                false if state.travel.going() => {}
                false => state.send_relative_motion(delta.into(), delta.into(), utime),
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.serve_output_requests(event_loop);
        let state = if let Some(state) = &mut self.state {
            state
        } else {
            return;
        };
        let Some(index) = state.nested_slot(id) else { return };
        if state.in_background() && is_input(&event) {
            return;
        }

        match event {
            WindowEvent::CloseRequested if state.outputs.len() > 1 => {
                match state.detach_output_at(index) {
                    Ok(slot) => {
                        if let OutputTarget::Nested(target) = slot.target {
                            self.retired.push(target);
                        }
                    }
                    Err(err) => tracing::warn!("closing a window: {err}"),
                }
                if let Some(state) = self.state.as_mut() {
                    state.outputs_changed();
                }
            }
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                let device = state.wgpu_state.device.clone();
                let Some(slot) = state.outputs.get_mut(index) else { return };
                let name = slot.info.name.clone();
                let Some(target) = slot.target.nested_mut() else { return };
                target.surface_config.width = size.width.max(1);
                target.surface_config.height = size.height.max(1);
                target.surface.configure(&device, &target.surface_config);
                let mode = nested_output(&target.window).current;
                state.resize_output(&name, size.width, size.height);
                state.set_output_mode(&name, mode);
                state.outputs.relayout();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                state.handle_keyboard(event);
                // winit owns the thread, so a `quit` action exits its loop here.
                if state.should_quit {
                    event_loop.exit();
                }
            }
            // The host's own shortcuts can keep a modifier's release from us.
            WindowEvent::ModifiersChanged(mods) => state.follow_host_modifiers(mods.state()),
            // Entering one window may come before leaving the other.
            WindowEvent::CursorEntered { .. } => {
                self.hovered.insert(id);
                state.cursor.inside = true;
            }
            WindowEvent::CursorLeft { .. } => {
                self.hovered.remove(&id);
                state.cursor.inside = !self.hovered.is_empty();
            }
            WindowEvent::CursorMoved { position, .. } => {
                state.handle_pointer_motion(index, position);
            }
            WindowEvent::MouseInput {
                state: btn_state,
                button,
                ..
            } => {
                state.handle_pointer_button(button, btn_state);
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                state.handle_pointer_axis(delta, phase == winit::event::TouchPhase::Ended);
            }
            WindowEvent::Touch(touch) if !state.touchscreen_borrowed() => state.handle_touch(touch),
            WindowEvent::Focused(focused) => {
                if !focused {
                    state.stop_travelling();
                    state.release_keys(|_| true);
                }
                state.borrow_focus(focused);
            }
            WindowEvent::RedrawRequested => {
                let dark = state.in_background() || state
                    .outputs
                    .get(index)
                    .is_some_and(|s| !s.power.on && s.target.nested().is_some_and(|t| t.dark_shown));
                // In the background, or off once a black frame has shown: nothing is presented and
                // no frame callbacks go out.
                if dark {
                    self.calloop.dispatch(Some(std::time::Duration::from_millis(16)), state).unwrap();
                    state.send_answers();
                    if state.should_quit {
                        event_loop.exit();
                        return;
                    }
                    if let Some(target) = state.nested_slot(id).and_then(|i| state.outputs.get(i)).and_then(|s| s.target.nested()) {
                        target.window.request_redraw();
                    }
                    return;
                }
                let started = Instant::now();
                state.reveal_pending();
                let dt_ms = state.cpu_dt_ms();
                state.tick_animations(dt_ms);
                if let Some(slot) = state.outputs.get_mut(index) {
                    slot.frame_stats.record_interval(dt_ms);
                }
                let ticked = Instant::now();

                let mut lost = None;
                let acquired = {
                    let device = &state.wgpu_state.device;
                    let Some(slot) = state.outputs.get_mut(index) else { return };
                    let name = slot.info.name.clone();
                    let Some(target) = slot.target.nested_mut() else { return };
                    match target.surface.get_current_texture() {
                        wgpu::CurrentSurfaceTexture::Success(t) => Some(t),
                        wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                            // Drawable this frame; reconfigure after present.
                            target.needs_reconfigure = true;
                            Some(t)
                        }
                        wgpu::CurrentSurfaceTexture::Outdated => {
                            target.surface.configure(device, &target.surface_config);
                            None
                        }
                        wgpu::CurrentSurfaceTexture::Timeout
                        | wgpu::CurrentSurfaceTexture::Occluded
                        | wgpu::CurrentSurfaceTexture::Validation => None,
                        wgpu::CurrentSurfaceTexture::Lost => {
                            target.surface.configure(device, &target.surface_config);
                            lost = Some((name, target.surface_config.width, target.surface_config.height));
                            None
                        }
                    }
                };
                if let Some((name, w, h)) = lost {
                    state.resize_output(&name, w, h);
                }

                if let Some(surface_texture) = acquired {
                    let view = surface_texture
                        .texture
                        .create_view(&wgpu::TextureViewDescriptor::default());
                    state.render_output(index, &view);
                    let feedback = state.take_frame_feedback(index);
                    // Measured before present: it blocks on the host compositor's vsync.
                    let sample = FrameSample {
                        tick: ticked - started,
                        render_cpu: ticked.elapsed(),
                        gpu_wait: None,
                        fenced: false,
                        total: started.elapsed(),
                    };
                    if let Some(slot) = state.outputs.get_mut(index) {
                        slot.frame_stats.record_frame(sample, &state.commit_stats);
                    }
                    state.wgpu_state.queue.present(surface_texture);
                    let device = state.wgpu_state.device.clone();
                    if let Some(slot) = state.outputs.get_mut(index) {
                        let off = !slot.power.on;
                        if let Some(target) = slot.target.nested_mut() {
                            target.dark_shown = off;
                        }
                    }
                    state.frame_submitted(index, feedback);
                    state.lock_frame_presented(index);
                    state.send_frame_callbacks(index);

                    if let Some(target) = state.outputs.get_mut(index).and_then(|s| s.target.nested_mut())
                        && std::mem::take(&mut target.needs_reconfigure)
                    {
                        target.surface.configure(&device, &target.surface_config);
                    }
                } else if let Some(slot) = state.outputs.get_mut(index) {
                    slot.frame_stats.record_skipped();
                }
                state.render_capture();
                state.poll_capture();

                self.calloop
                    .dispatch(Some(std::time::Duration::from_millis(1)), state)
                    .unwrap();
                state.send_answers();
                if state.should_quit {
                    event_loop.exit();
                    return;
                }

                // By window: the dispatch may have removed an output and moved the slots.
                if let Some(target) = state.nested_slot(id).and_then(|i| state.outputs.get(i)).and_then(|s| s.target.nested()) {
                    target.window.request_redraw();
                }
            }
            _ => (),
        }
    }
}

fn nested_output(window: &Window) -> OutputInfo {
    let size = window.inner_size();
    let refresh = window
        .current_monitor()
        // Wayland hosts name the monitor only once the window is mapped.
        .or_else(|| window.available_monitors().next())
        .and_then(|m| m.refresh_rate_millihertz())
        .unwrap_or(60_000);
    OutputInfo::nested(size.width as i32, size.height as i32, refresh as i32)
}

pub fn run(config: SpatilConfig) {
    let event_loop = EventLoop::new().unwrap();
    let backend::Harness {
        calloop,
        display_handle,
        config_watcher,
        socket_name,
    } = match backend::harness(&config) {
        Ok(harness) => harness,
        Err(err) => {
            tracing::error!("Spatil cannot start: {err}");
            std::process::exit(1);
        }
    };

    let mut app = SpatilApp {
        state: None,
        gpu: None,
        retired: Vec::new(),
        hovered: Default::default(),
        display_handle,
        calloop,
        config,
        _config_watcher: config_watcher,
        socket_name,
    };

    event_loop.run_app(&mut app).unwrap();
    if let Some(state) = app.state.as_mut() {
        state.shutdown();
    }
}
