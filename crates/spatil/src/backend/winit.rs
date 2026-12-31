use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay::reexports::calloop::EventLoop as CalloopEventLoop;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, LoopSignal, Mode, PostAction};
use smithay::reexports::wayland_server::DisplayHandle;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::platform::pump_events::{EventLoopExtPumpEvents, PumpStatus};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Window, WindowId};
use spatil_config::SpatilConfig;

use crate::backend::{self, OutputTarget, nested};
use crate::output::OutputInfo;
use crate::outputs::{NewOutput, OutputRequest, OutputSpec};
use crate::redraw::{Paint, Painted};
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
    loop_handle: LoopHandle<'static, SpatilState>,
    loop_signal: LoopSignal,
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
    pub(super) dark_shown: bool,
}

impl SpatilState {
    fn nested_slot(&self, id: WindowId) -> Option<usize> {
        self.outputs.iter().position(|s| s.target.nested().is_some_and(|t| t.window.id() == id))
    }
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
    fn window_resized(&mut self, index: usize, size: winit::dpi::PhysicalSize<u32>) {
        let device = self.wgpu_state.device.clone();
        let Some(slot) = self.outputs.get_mut(index) else { return };
        let name = slot.info.name.clone();
        let Some(target) = slot.target.nested_mut() else { return };
        target.surface_config.width = size.width.max(1);
        target.surface_config.height = size.height.max(1);
        target.surface.configure(&device, &target.surface_config);
        // Its new monitor may have another rate.
        let refresh = refresh_of(&target.window);
        self.nested_resized(&name, size.width, size.height, refresh);
    }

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
        if resized {
            self.resize_output(&name, size.width, size.height);
            self.outputs.relayout();
        }
        self.wake("a screen");
    }

    /// The host has shown the last frame of window `index`, or wants one.
    fn window_answered(&mut self, index: usize) {
        let Some(slot) = self.outputs.get_mut(index) else { return };
        let painting = &mut slot.painting;
        let hidden = std::mem::take(&mut painting.unanswered);
        let flying = matches!(painting.paint, Paint::Flying { .. });
        painting.paint.land();
        if hidden || !flying {
            painting.want("the host's window");
        }
    }

    pub(crate) fn paint_window(&mut self, index: usize) -> Painted {
        let hidden = self.outputs.get(index).is_some_and(|slot| slot.painting.unanswered);
        // The host would keep us waiting for a picture that nobody sees.
        let acquire = move |state: &mut Self, index| if hidden { None } else { acquire_window(state, index) };
        let shown = self.draw_frame(index, acquire, present_window);
        if shown && let Some(target) = self.outputs.get(index).and_then(|slot| slot.target.nested()) {
            target.window.request_redraw();
        }
        if shown || hidden { Painted::Flying } else { Painted::Not }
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
            target: OutputTarget::Nested(nested_target(window, surface, surface_config)),
            target_size: render_size,
        });
        state.note_scale(&name, spec);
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
                OutputRequest::Resize(name, width, height) => {
                    let Some(state) = self.state.as_mut() else { continue };
                    let index = state.outputs.index_of(&name);
                    let window = index.and_then(|i| state.outputs.get(i)).and_then(|s| s.target.nested()).map(|t| t.window.clone());
                    let (Some(index), Some(window)) = (index, window) else {
                        tracing::warn!("debug_output_resize: no output called {name}");
                        continue;
                    };
                    // Granted at once, or the host answers with a size of its own later.
                    if let Some(size) = window.request_inner_size(winit::dpi::PhysicalSize::new(width, height)) {
                        state.window_resized(index, size);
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

impl ApplicationHandler for SpatilApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_none() {
            let specs = nested::specs(&self.config);
            let window = open_window(event_loop, "nested", specs.first().copied()).unwrap();

            let (wgpu_state, swapchain) = pollster::block_on(WgpuState::new_winit(window.clone(), &self.config));
            backend::export_socket(&self.socket_name);
            let (surface, surface_config) = (swapchain.surface, swapchain.config);
            self.gpu = Some((swapchain.instance, swapchain.adapter));

            let info = nested_output(&window);
            let render_size = (surface_config.width, surface_config.height);
            let mut state = SpatilState::new(
                self.display_handle.clone(),
                self.loop_handle.clone(),
                self.loop_signal.clone(),
                wgpu_state,
                self.config.clone(),
            );
            state.add_output(NewOutput {
                info,
                target: OutputTarget::Nested(nested_target(window, surface, surface_config)),
                target_size: render_size,
            });
            if let Some(&spec) = specs.first() {
                state.note_scale("nested", spec);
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

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.retired.clear();
        self.serve_output_requests(event_loop);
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
                state.window_resized(index, size);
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
                state.wake("the pointer");
            }
            WindowEvent::CursorLeft { .. } => {
                self.hovered.remove(&id);
                state.cursor.inside = !self.hovered.is_empty();
                state.wake("the pointer");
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
                state.wake("the window's focus");
            }
            // Shown again: the host has kept none of it.
            WindowEvent::Occluded(false) => state.wake("the window is seen again"),
            WindowEvent::RedrawRequested => {
                state.window_answered(index);
            }
            _ => (),
        }
    }
}

/// The window's next picture; None when the host has none to give.
fn acquire_window(state: &mut SpatilState, index: usize) -> Option<(wgpu::SurfaceTexture, wgpu::TextureView)> {
    let device = state.wgpu_state.device.clone();
    let slot = state.outputs.get_mut(index)?;
    let name = slot.info.name.clone();
    let target = slot.target.nested_mut()?;
    let texture = match target.surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(texture) => texture,
        wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
            // Drawable this frame; reconfigure after present.
            target.needs_reconfigure = true;
            texture
        }
        wgpu::CurrentSurfaceTexture::Outdated => {
            target.surface.configure(&device, &target.surface_config);
            return None;
        }
        wgpu::CurrentSurfaceTexture::Timeout
        | wgpu::CurrentSurfaceTexture::Occluded
        | wgpu::CurrentSurfaceTexture::Validation => return None,
        wgpu::CurrentSurfaceTexture::Lost => {
            target.surface.configure(&device, &target.surface_config);
            let (width, height) = (target.surface_config.width, target.surface_config.height);
            state.resize_output(&name, width, height);
            return None;
        }
    };
    let view = texture.texture.create_view(&wgpu::TextureViewDescriptor::default());
    Some((texture, view))
}

fn present_window(state: &mut SpatilState, index: usize, texture: wgpu::SurfaceTexture) {
    // Asks the host to say when it has shown this one.
    if let Some(target) = state.outputs.get(index).and_then(|s| s.target.nested()) {
        target.window.pre_present_notify();
    }
    state.wgpu_state.queue.present(texture);
    let device = state.wgpu_state.device.clone();
    if let Some(target) = state.outputs.get_mut(index).and_then(|s| s.target.nested_mut())
        && std::mem::take(&mut target.needs_reconfigure)
    {
        target.surface.configure(&device, &target.surface_config);
    }
}

fn refresh_of(window: &Window) -> i32 {
    window
        .current_monitor()
        // Wayland hosts name the monitor only once the window is mapped.
        .or_else(|| window.available_monitors().next())
        .and_then(|m| m.refresh_rate_millihertz())
        .unwrap_or(60_000) as i32
}

fn nested_output(window: &Window) -> OutputInfo {
    let size = window.inner_size();
    OutputInfo::nested(size.width as i32, size.height as i32, refresh_of(window))
}

/// winit's own file descriptor, readable when the host said something.
struct Host(std::os::fd::RawFd);

impl Host {
    /// # Safety
    /// `event_loop` must outlive what is made of it.
    unsafe fn of(event_loop: &EventLoop<()>) -> Self {
        Self(event_loop.as_raw_fd())
    }
}

impl AsFd for Host {
    fn as_fd(&self) -> BorrowedFd<'_> {
        // SAFETY: by the promise made to `Host::of`.
        unsafe { BorrowedFd::borrow_raw(self.0) }
    }
}

/// Our loop runs, and winit is a source in it: with nothing to draw, apps and timers are still heard.
fn run_in_window(event_loop: &mut EventLoop<()>, calloop: &mut CalloopEventLoop<'static, SpatilState>, app: &mut SpatilApp) {
    let mut exits = false;
    let mut pump = |app: &mut SpatilApp| matches!(event_loop.pump_app_events(Some(Duration::ZERO), app), PumpStatus::Exit(_));
    while !exits {
        exits = pump(app);
        let Some(state) = app.state.as_mut() else { continue };
        let painted = state.paint_screens();
        state.send_answers();
        if state.should_quit {
            break;
        }
        // Presenting reads the host's socket, so what it said may be waiting in memory.
        let wait = painted.then_some(Duration::ZERO);
        if let Err(err) = calloop.dispatch(wait, state) {
            tracing::error!("event loop: {err}");
            break;
        }
    }
    if !exits && let Some(state) = app.state.as_mut() {
        state.send_answers();
    }
}

pub fn run(config: SpatilConfig) {
    let mut event_loop = EventLoop::new().unwrap();
    let backend::Harness {
        mut calloop,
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
        loop_handle: calloop.handle(),
        loop_signal: calloop.get_signal(),
        config,
        _config_watcher: config_watcher,
        socket_name,
    };

    // SAFETY: `event_loop` outlives `calloop`'s last turn, below.
    let host = Generic::new(unsafe { Host::of(&event_loop) }, Interest::READ, Mode::Level);
    let watched = calloop.handle().insert_source(host, |_, _, _: &mut SpatilState| Ok(PostAction::Continue));
    if let Err(err) = watched {
        tracing::error!("Spatil cannot start: the desktop's events can't be watched: {err}");
        std::process::exit(1);
    }
    run_in_window(&mut event_loop, &mut calloop, &mut app);
    if let Some(state) = app.state.as_mut() {
        state.shutdown();
    }
}
