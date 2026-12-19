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

use crate::backend;
use crate::frame_stats::FrameSample;
use crate::output::OutputInfo;
use crate::renderer::WgpuState;
use crate::state::SpatilState;

struct SpatilApp {
    state: Option<SpatilState>,
    window: Option<Arc<Window>>,
    // Backend-owned (not WgpuState) because acquire/present is winit-specific.
    surface: Option<wgpu::Surface<'static>>,
    surface_config: Option<wgpu::SurfaceConfiguration>,
    needs_reconfigure: bool,
    /// The screen is off and its black frame has been presented.
    dark_shown: bool,
    display_handle: DisplayHandle,
    calloop: CalloopEventLoop<'static, SpatilState>,
    config: SpatilConfig,
    _config_watcher: Option<notify::RecommendedWatcher>,
    socket_name: String,
}

impl ApplicationHandler for SpatilApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            // The app id lets the host compositor's window rules find the nested window.
            let window_attributes =
                WindowAttributesExtWayland::with_name(Window::default_attributes(), "spatil-nested", "")
                    .with_title("Spatil Compositor");
            let window = Arc::new(event_loop.create_window(window_attributes).unwrap());
            // Spatil draws the cursor itself, so the host's must not show over it.
            window.set_cursor_visible(false);
            self.window = Some(window.clone());

            let (wgpu_state, surface, surface_config) =
                pollster::block_on(WgpuState::new_winit(window.clone(), &self.config));
            backend::export_socket(&self.socket_name);
            self.surface = Some(surface);
            self.surface_config = Some(surface_config);

            let output_info = nested_output(&window);
            let state = SpatilState::new(
                self.display_handle.clone(),
                self.calloop.handle(),
                self.calloop.get_signal(),
                wgpu_state,
                self.config.clone(),
                output_info,
            );

            self.state = Some(state);
            if let Some(state) = self.state.as_mut() {
                state.begin_session();
                state.start_borrowing();
            }
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device: DeviceId, event: DeviceEvent) {
        // The host's raw mouse delta: what relative-pointer clients see, nested.
        if let (Some(state), DeviceEvent::MouseMotion { delta }) = (&mut self.state, event) {
            let utime = Instant::now().duration_since(state.start_time).as_micros() as u64;
            state.send_relative_motion(delta.into(), delta.into(), utime);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let state = if let Some(state) = &mut self.state {
            state
        } else {
            return;
        };

        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let (Some(surface), Some(surface_config)) =
                    (&self.surface, &mut self.surface_config)
                {
                    surface_config.width = size.width.max(1);
                    surface_config.height = size.height.max(1);
                    surface.configure(&state.wgpu_state.device, surface_config);
                    state.wgpu_state.resize(size.width, size.height);
                }
                if let Some(window) = &self.window {
                    state.set_output_mode(nested_output(window).current);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                state.handle_keyboard(event);
                // winit owns the thread, so a `quit` action exits its loop here.
                if state.should_quit {
                    event_loop.exit();
                }
            }
            WindowEvent::CursorEntered { .. } => state.cursor.inside = true,
            WindowEvent::CursorLeft { .. } => state.cursor.inside = false,
            WindowEvent::CursorMoved { position, .. } => {
                state.handle_pointer_motion(position);
            }
            WindowEvent::MouseInput {
                state: btn_state,
                button,
                ..
            } => {
                state.handle_pointer_button(button, btn_state);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                state.handle_pointer_axis(delta);
            }
            WindowEvent::Touch(touch) if !state.touchscreen_borrowed() => state.handle_touch(touch),
            WindowEvent::Focused(focused) => state.borrow_focus(focused),
            WindowEvent::RedrawRequested => {
                // Off: one black frame, then nothing is presented and no frame callbacks go out.
                if state.wgpu_state.output_off && self.dark_shown {
                    self.calloop.dispatch(Some(std::time::Duration::from_millis(16)), state).unwrap();
                    state.display_handle.flush_clients().unwrap();
                    if state.should_quit {
                        event_loop.exit();
                        return;
                    }
                    if let Some(window) = &self.window {
                        window.request_redraw();
                    }
                    return;
                }
                let started = Instant::now();
                state.reveal_pending();
                let dt_ms = state.cpu_dt_ms();
                state.tick_animations(dt_ms);
                state.frame_stats.record_interval(dt_ms);
                let ticked = Instant::now();

                let surface = self.surface.as_ref().unwrap();
                let surface_config = self.surface_config.as_mut().unwrap();

                let acquired = match surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(t) => Some(t),
                    wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                        // Drawable this frame; reconfigure after present.
                        self.needs_reconfigure = true;
                        Some(t)
                    }
                    wgpu::CurrentSurfaceTexture::Outdated => {
                        surface.configure(&state.wgpu_state.device, surface_config);
                        None
                    }
                    wgpu::CurrentSurfaceTexture::Timeout
                    | wgpu::CurrentSurfaceTexture::Occluded
                    | wgpu::CurrentSurfaceTexture::Validation => None,
                    wgpu::CurrentSurfaceTexture::Lost => {
                        surface.configure(&state.wgpu_state.device, surface_config);
                        state
                            .wgpu_state
                            .resize(surface_config.width, surface_config.height);
                        None
                    }
                };

                if let Some(surface_texture) = acquired {
                    let view = surface_texture
                        .texture
                        .create_view(&wgpu::TextureViewDescriptor::default());
                    state.wgpu_state.render(&mut state.world, &view);
                    let feedback = state.take_frame_feedback();
                    // Measured before present: it blocks on the host compositor's vsync.
                    state.frame_stats.record_frame(FrameSample {
                        tick: ticked - started,
                        render_cpu: ticked.elapsed(),
                        gpu_wait: None,
                        total: started.elapsed(),
                    });
                    state.wgpu_state.queue.present(surface_texture);
                    self.dark_shown = state.wgpu_state.output_off;
                    state.frame_submitted(feedback);
                    state.lock_frame_presented();
                    state.send_frame_callbacks();

                    if self.needs_reconfigure {
                        self.needs_reconfigure = false;
                        surface.configure(&state.wgpu_state.device, surface_config);
                    }
                } else {
                    state.frame_stats.record_skipped();
                }
                state.render_capture();
                state.poll_capture();

                self.calloop
                    .dispatch(Some(std::time::Duration::from_millis(1)), state)
                    .unwrap();
                state.display_handle.flush_clients().unwrap();
                if state.should_quit {
                    event_loop.exit();
                    return;
                }

                if let Some(window) = &self.window {
                    window.request_redraw();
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
        window: None,
        surface: None,
        surface_config: None,
        needs_reconfigure: false,
        dark_shown: false,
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
