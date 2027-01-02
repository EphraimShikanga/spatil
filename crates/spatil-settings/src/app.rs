//! The `spatil-settings` window (winit + wgpu).

use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};
use spatil_config::SpatilConfig;
use spatil_hud::canvas::Canvas;
use spatil_hud::hudlog::HudLog;
use spatil_hud::render::{HudRenderer, gpu};
use spatil_hud::tone::Look;

use crate::settings::{HEIGHT, Settings, Values, WIDTH};

/// One frame of the client into `hud`'s lists: the window, then any open menu above it.
pub fn frame(settings: &mut Settings, hud: &mut HudRenderer, log: &mut HudLog) {
    hud.panels.clear();
    hud.text_runs.clear();
    hud.tray_layout.clear();
    hud.overlay_panels.clear();
    hud.overlay_runs.clear();
    hud.segments.clear();
    let mut canvas = Canvas::new(&settings.font, log.enabled());
    settings.draw(&mut canvas);
    spatil_hud::canvas::commit(hud, log, canvas);
    let font = settings.font.clone();
    settings.menu.draw(&font, 13.0, &mut hud.overlay_panels, &mut hud.overlay_runs);
}

struct App {
    config: SpatilConfig,
    window: Option<Arc<Window>>,
    surface: Option<wgpu::Surface<'static>>,
    surface_config: Option<wgpu::SurfaceConfiguration>,
    hud: Option<HudRenderer>,
    settings: Settings,
    log: HudLog,
    last: Instant,
    pointer: (f64, f64),
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Spatil Settings")
            .with_inner_size(LogicalSize::new(WIDTH as f64, HEIGHT as f64))
            .with_resizable(false)
            .with_decorations(false)
            .with_transparent(true);
        let window = Arc::new(event_loop.create_window(attrs).expect("a window"));
        let size = window.inner_size();
        let gpu = pollster::block_on(gpu::open_window(window.clone(), (size.width, size.height), |_| wgpu::Features::empty()));
        self.hud = Some(HudRenderer::new(
            &gpu.device,
            &gpu.queue,
            gpu.config.format,
            (gpu.config.width, gpu.config.height),
            window.scale_factor() as f32,
            &self.config.shell,
        ));
        self.window = Some(window);
        self.surface = Some(gpu.surface);
        self.surface_config = Some(gpu.config);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let scale = self.window.as_ref().map_or(1.0, |w| w.scale_factor());
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed && event.logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape) {
                    if self.settings.menu.is_open() {
                        self.settings.menu.close();
                    } else {
                        event_loop.exit();
                    }
                }
            }
            WindowEvent::Resized(size) => {
                if let (Some(surface), Some(config), Some(hud)) = (&self.surface, &mut self.surface_config, &mut self.hud) {
                    config.width = size.width.max(1);
                    config.height = size.height.max(1);
                    surface.configure(&hud.device, config);
                    hud.resize(config.width, config.height);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x / scale, position.y / scale);
                self.settings.motion(self.pointer);
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                self.settings.press(self.pointer)
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => self.settings.held = None,
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 40.0) as f32,
                };
                self.settings.scroll_by(notches);
            }
            WindowEvent::RedrawRequested => self.redraw(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

impl App {
    fn redraw(&mut self) {
        let dt = self.last.elapsed().as_secs_f32() * 1000.0;
        self.last = Instant::now();
        let (stiffness, damping) = (self.config.animation.spring_stiffness, self.config.animation.spring_damping);
        self.settings.tick(dt.min(50.0), stiffness, damping);
        let (Some(surface), Some(config), Some(hud)) = (&self.surface, &self.surface_config, &mut self.hud) else {
            return;
        };
        frame(&mut self.settings, hud, &mut self.log);
        let texture = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(&hud.device, config);
                return;
            }
            _ => return,
        };
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor::default());
        hud.render(&view, [0.0; 4]);
        hud.queue.present(texture);
    }
}

pub fn run() {
    let config = SpatilConfig::load();
    Look::from_config(&config).wear();
    spatil_hud::text::warm_fonts(|| {});
    while !spatil_hud::text::fonts_ready() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let settings = Settings::new(Values::from_config(&config), SpatilConfig::config_path(), &config.shell.font);
    let event_loop = EventLoop::new().expect("an event loop");
    let mut app = App {
        config,
        window: None,
        surface: None,
        surface_config: None,
        hud: None,
        settings,
        log: HudLog::default(),
        last: Instant::now(),
        pointer: (0.0, 0.0),
    };
    if let Err(err) = event_loop.run_app(&mut app) {
        eprintln!("spatil-settings: {err}");
    }
}
