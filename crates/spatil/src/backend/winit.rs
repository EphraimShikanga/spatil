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
use crate::outputs::NewOutput;
use crate::renderer::WgpuState;
use crate::state::SpatilState;

struct SpatilApp {
    state: Option<SpatilState>,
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
}

impl ApplicationHandler for SpatilApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_none() {
            // The app id lets the host compositor's window rules find the nested window.
            let window_attributes =
                WindowAttributesExtWayland::with_name(Window::default_attributes(), "spatil-nested", "")
                    .with_title("Spatil Compositor");
            let window = Arc::new(event_loop.create_window(window_attributes).unwrap());
            // Spatil draws the cursor itself, so the host's must not show over it.
            window.set_cursor_visible(false);

            let (wgpu_state, surface, surface_config) =
                pollster::block_on(WgpuState::new_winit(window.clone(), &self.config));
            backend::export_socket(&self.socket_name);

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
                target: OutputTarget::Nested(NestedTarget {
                    window,
                    surface,
                    surface_config,
                    needs_reconfigure: false,
                    dark_shown: false,
                }),
                render_size,
                position: (0, 0).into(),
            });
            state.begin_session();
            state.start_borrowing();
            self.state = Some(state);
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device: DeviceId, event: DeviceEvent) {
        // The host's raw mouse delta: what relative-pointer clients see, nested.
        if let (Some(state), DeviceEvent::MouseMotion { delta }) = (&mut self.state, event) {
            let utime = Instant::now().duration_since(state.start_time).as_micros() as u64;
            state.send_relative_motion(delta.into(), delta.into(), utime);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let state = if let Some(state) = &mut self.state {
            state
        } else {
            return;
        };
        let Some(index) = state.nested_slot(id) else { return };

        match event {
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
                state.handle_pointer_motion(index, position);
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
                let dark = state
                    .outputs
                    .get(index)
                    .is_some_and(|s| !s.power.on && s.target.nested().is_some_and(|t| t.dark_shown));
                // Off: one black frame, then nothing is presented and no frame callbacks go out.
                if dark {
                    self.calloop.dispatch(Some(std::time::Duration::from_millis(16)), state).unwrap();
                    state.display_handle.flush_clients().unwrap();
                    if state.should_quit {
                        event_loop.exit();
                        return;
                    }
                    if let Some(target) = state.outputs.get(index).and_then(|s| s.target.nested()) {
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
                state.render_capture(index);
                state.poll_capture();

                self.calloop
                    .dispatch(Some(std::time::Duration::from_millis(1)), state)
                    .unwrap();
                state.display_handle.flush_clients().unwrap();
                if state.should_quit {
                    event_loop.exit();
                    return;
                }

                if let Some(target) = state.outputs.get(index).and_then(|s| s.target.nested()) {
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
