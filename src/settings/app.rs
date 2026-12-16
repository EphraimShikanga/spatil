//! The `spatil-settings` window (winit + wgpu) and its offscreen `--snapshot`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

use crate::config::SpatilConfig;
use crate::renderer::WgpuState;
use crate::settings::{HEIGHT, Section, Settings, Values, WIDTH};
use crate::hud::canvas::Canvas;
use crate::hud::hudlog::HudLog;

/// One frame of the client into `wgpu`'s HUD lists: the window, then any open menu above it.
pub fn frame(settings: &mut Settings, wgpu: &mut WgpuState, log: &mut HudLog) {
    wgpu.panels.clear();
    wgpu.text_runs.clear();
    wgpu.tray_layout.clear();
    wgpu.overlay_panels.clear();
    wgpu.overlay_runs.clear();
    wgpu.hud_segments.clear();
    let mut canvas = Canvas::new(&settings.font, log.enabled);
    settings.draw(&mut canvas);
    crate::hud::canvas::commit(wgpu, log, canvas);
    let font = settings.font.clone();
    settings.menu.draw(&font, 13.0, &mut wgpu.overlay_panels, &mut wgpu.overlay_runs);
}

struct App {
    config: SpatilConfig,
    window: Option<Arc<Window>>,
    surface: Option<wgpu::Surface<'static>>,
    surface_config: Option<wgpu::SurfaceConfiguration>,
    wgpu: Option<WgpuState>,
    world: hecs::World,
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
        let (mut wgpu, surface, surface_config) = pollster::block_on(WgpuState::new_winit(window.clone(), &self.config));
        wgpu.hud_scale = window.scale_factor() as f32;
        wgpu.flat_backdrop = Some([0.0, 0.0, 0.0, 0.0]);
        self.window = Some(window);
        self.surface = Some(surface);
        self.surface_config = Some(surface_config);
        self.wgpu = Some(wgpu);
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
                if let (Some(surface), Some(config), Some(wgpu)) = (&self.surface, &mut self.surface_config, &mut self.wgpu) {
                    config.width = size.width.max(1);
                    config.height = size.height.max(1);
                    surface.configure(&wgpu.device, config);
                    wgpu.resize(config.width, config.height);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x / scale, position.y / scale);
                self.settings.motion(self.pointer.into());
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => match state {
                ElementState::Pressed => self.settings.press(self.pointer.into()),
                ElementState::Released => self.settings.release(),
            },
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
        let (Some(surface), Some(config), Some(wgpu)) = (&self.surface, &self.surface_config, &mut self.wgpu) else {
            return;
        };
        frame(&mut self.settings, wgpu, &mut self.log);
        let texture = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(&wgpu.device, config);
                return;
            }
            _ => return,
        };
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor::default());
        wgpu.render(&mut self.world, &view);
        wgpu.queue.present(texture);
    }
}

pub fn run() {
    let config = SpatilConfig::load();
    crate::hud::text::warm_fonts(|| {});
    while !crate::hud::text::fonts_ready() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let settings = Settings::new(Values::from_config(&config), SpatilConfig::config_path(), &config.shell.font);
    let event_loop = EventLoop::new().expect("an event loop");
    let mut app = App {
        config,
        window: None,
        surface: None,
        surface_config: None,
        wgpu: None,
        world: hecs::World::new(),
        settings,
        log: HudLog::default(),
        last: Instant::now(),
        pointer: (0.0, 0.0),
    };
    if let Err(err) = event_loop.run_app(&mut app) {
        eprintln!("spatil-settings: {err}");
    }
}

/// `--snapshot <dir>`: each designed section offscreen at 1x and 2x on the design's values,
/// with a layout record and the crop of the reference it is (the window at 40,30 in it).
pub fn snapshot(dir: &std::path::Path) {
    let config = SpatilConfig::load();
    crate::hud::text::warm_fonts(|| {});
    while !crate::hud::text::fonts_ready() {
        std::thread::sleep(Duration::from_millis(10));
    }
    for scale in [1u32, 2] {
        let (w, h) = (WIDTH as u32 * scale, HEIGHT as u32 * scale);
        let mut gpu = match crate::hud::render::snapshot::headless_sized(&config, w, h) {
            Ok(g) => g,
            Err(err) => {
                eprintln!("spatil-settings snapshot: {err}");
                return;
            }
        };
        gpu.hud_scale = scale as f32;
        gpu.flat_backdrop = Some([0.0, 0.0, 0.0, 1.0]);
        let shooter = match crate::hud::render::snapshot::Snapshotter::sized(&gpu, dir, w, h) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("spatil-settings snapshot: {err}");
                return;
            }
        };
        let mut world = hecs::World::new();
        for (section, name, reference) in [
            (Section::World, "settings-world", "SettingsScene"),
            (Section::Familiar, "settings-familiar", "SettingsFamiliar"),
            (Section::Agent, "settings-agent", "SettingsAgent"),
        ] {
            let mut settings = Settings::new(Values::design(), None, &config.shell.font);
            settings.section = section;
            let mut log = HudLog { enabled: scale == 1, entries: Vec::new() };
            frame(&mut settings, &mut gpu, &mut log);
            let suffix = if scale == 1 { String::new() } else { format!("@{scale}x") };
            match shooter.capture(&mut gpu, &mut world, &format!("{name}{suffix}")) {
                Ok(path) => println!("{}", path.display()),
                Err(err) => eprintln!("spatil-settings snapshot {name}: {err}"),
            }
            if scale == 1 {
                let _ = std::fs::write(dir.join(format!("{name}.layout.json")), log.json());
                let crop = serde_json::json!({ "reference": reference, "ours": [0.0, 0.0, WIDTH, HEIGHT], "at": [40.0, 30.0] });
                let _ = std::fs::write(dir.join(format!("{name}.crop.json")), crop.to_string());
            }
        }
    }
}
