//! Cursor themes, which cursor is shown, and where it is drawn.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use smithay::input::pointer::{CursorIcon, CursorImageStatus, CursorImageSurfaceData};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Point};
use smithay::wayland::compositor::{BufferAssignment, SurfaceAttributes, get_role, with_states};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::seat::CURSOR_IMAGE_ROLE;
use smithay::wayland::shm::with_buffer_contents;
use xcursor::parser::Image;

use crate::renderer::cursor::{CursorDraw, CursorSource};
use crate::state::held_buffers::attached_buffer;
use crate::state::SpatilState;

pub const DEFAULT_THEME: &str = "default";
pub const DEFAULT_SIZE: u32 = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorSettings {
    pub theme: String,
    pub size: u32,
}

impl CursorSettings {
    pub fn resolve(config: &spatil_config::Cursor, env_theme: Option<&str>, env_size: Option<&str>) -> Self {
        let theme = Some(config.theme.trim())
            .filter(|t| !t.is_empty())
            .or(env_theme.map(str::trim).filter(|t| !t.is_empty()))
            .unwrap_or(DEFAULT_THEME)
            .to_string();
        let size = Some(config.size)
            .filter(|s| *s > 0)
            .or_else(|| env_size.and_then(|s| s.trim().parse().ok()).filter(|s: &u32| *s > 0))
            .unwrap_or(DEFAULT_SIZE);
        Self { theme, size }
    }

    /// From the config and the environment Spatil started in.
    pub fn from_config(config: &spatil_config::Cursor) -> Self {
        let (theme, size) = startup_env();
        Self::resolve(config, theme.as_deref(), size.as_deref())
    }
}

fn startup_env() -> &'static (Option<String>, Option<String>) {
    static ENV: OnceLock<(Option<String>, Option<String>)> = OnceLock::new();
    ENV.get_or_init(|| (std::env::var("XCURSOR_THEME").ok(), std::env::var("XCURSOR_SIZE").ok()))
}

/// One image of a cursor: premultiplied ARGB8888, little-endian (`[B, G, R, A]` per pixel).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub hotspot: (i32, i32),
    pub delay_ms: u32,
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XCursor {
    pub frames: Vec<Frame>,
    cycle_ms: u32,
}

impl XCursor {
    /// Keeps the frames of the nominal size nearest `size`. xcursor's `pixels_rgba` is the
    /// file's byte order, which is little-endian ARGB despite the name.
    pub fn from_images(images: Vec<Image>, size: u32) -> Option<Self> {
        let nearest = images.iter().min_by_key(|i| i.size.abs_diff(size))?.size;
        let frames: Vec<Frame> = images
            .into_iter()
            .filter(|i| i.size == nearest)
            .map(|i| Frame {
                width: i.width,
                height: i.height,
                hotspot: (i.xhot as i32, i.yhot as i32),
                delay_ms: i.delay,
                pixels: i.pixels_rgba,
            })
            .collect();
        let cycle_ms = frames.iter().map(|f| f.delay_ms).sum();
        (!frames.is_empty()).then_some(Self { frames, cycle_ms })
    }

    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1 && self.cycle_ms > 0
    }

    pub fn frame_at(&self, elapsed_ms: u64) -> (usize, &Frame) {
        if !self.is_animated() {
            return (0, &self.frames[0]);
        }
        let mut t = (elapsed_ms % self.cycle_ms as u64) as u32;
        for (i, frame) in self.frames.iter().enumerate() {
            if t < frame.delay_ms {
                return (i, frame);
            }
            t -= frame.delay_ms;
        }
        (self.frames.len() - 1, self.frames.last().unwrap())
    }

    /// The arrow shown when no theme is installed at all.
    pub fn builtin() -> Self {
        const ART: &[&str] = &[
            "X",
            "XX",
            "X.X",
            "X..X",
            "X...X",
            "X....X",
            "X.....X",
            "X......X",
            "X.......X",
            "X........X",
            "X.........X",
            "X..........X",
            "X......XXXXXX",
            "X...X..X",
            "X..XX..X",
            "X.X X..X",
            "XX  X..X",
            "X    X..X",
            "     X..X",
            "     X..X",
            "      XX",
        ];
        let (width, height) = (13u32, ART.len() as u32);
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        for (y, row) in ART.iter().enumerate() {
            for (x, ch) in row.bytes().enumerate() {
                let px: [u8; 4] = match ch {
                    b'.' => [0xFF; 4],
                    b'X' => [0x00, 0x00, 0x00, 0xFF],
                    _ => continue,
                };
                let off = (y * width as usize + x) * 4;
                pixels[off..off + 4].copy_from_slice(&px);
            }
        }
        Self { frames: vec![Frame { width, height, hotspot: (0, 0), delay_ms: 0, pixels }], cycle_ms: 0 }
    }
}

impl XCursor {
    /// A white dot with a dark rim, readable on anything, its hotspot in the middle.
    fn dot(scale: f64) -> Self {
        const CORE: f64 = 3.0;
        const RIM: f64 = 1.5;
        let scale = scale.max(0.5);
        let (core, edge) = (CORE * scale, (CORE + RIM) * scale);
        let side = 2 * (edge + 1.0).ceil() as u32;
        let middle = side as f64 / 2.0;
        let cover = |radius: f64, d: f64| (radius - d + 0.5).clamp(0.0, 1.0);
        let pixels = (0..side * side)
            .flat_map(|i| {
                let (x, y) = ((i % side) as f64 + 0.5 - middle, (i / side) as f64 + 0.5 - middle);
                let d = x.hypot(y);
                let white = cover(core, d);
                let alpha = white + (1.0 - white) * cover(edge, d) * 0.7;
                let [white, alpha] = [white, alpha].map(|v| (v * 255.0).round() as u8);
                [white, white, white, alpha]
            })
            .collect();
        let hotspot = (side as i32 / 2, side as i32 / 2);
        Self { frames: vec![Frame { width: side, height: side, hotspot, delay_ms: 0, pixels }], cycle_ms: 0 }
    }
}

pub type Loader = Box<dyn Fn(&str) -> Option<Vec<Image>> + Send>;

pub fn theme_loader(theme: &str) -> Loader {
    let theme = xcursor::CursorTheme::load(theme);
    Box::new(move |name| {
        let path = theme.load_icon(name)?;
        let bytes = std::fs::read(path).ok()?;
        xcursor::parser::parse_xcursor(&bytes)
    })
}

/// A theme's cursors by name, loaded on first use.
pub struct CursorTheme {
    pub settings: CursorSettings,
    loader: Loader,
    cache: HashMap<String, Option<Arc<XCursor>>>,
    default: Option<Arc<XCursor>>,
}

impl CursorTheme {
    pub fn load(settings: CursorSettings) -> Self {
        let loader = theme_loader(&settings.theme);
        Self::with_loader(settings, loader)
    }

    pub fn with_loader(settings: CursorSettings, loader: Loader) -> Self {
        Self { settings, loader, cache: HashMap::new(), default: None }
    }

    fn by_name(&mut self, name: &str, size: u32) -> Option<Arc<XCursor>> {
        let loader = &self.loader;
        self.cache
            .entry(format!("{name}/{size}"))
            .or_insert_with(|| loader(name).and_then(|images| XCursor::from_images(images, size)).map(Arc::new))
            .clone()
    }

    fn by_icon(&mut self, icon: CursorIcon, size: u32) -> Option<(String, Arc<XCursor>)> {
        std::iter::once(icon.name())
            .chain(icon.alt_names().iter().copied())
            .find_map(|name| self.by_name(name, size).map(|c| (name.to_string(), c)))
    }

    /// The theme's cursor for `icon`, with its file name; "default" when the theme has none,
    /// and the built-in arrow when there is no theme at all.
    pub fn get(&mut self, icon: CursorIcon) -> (String, Arc<XCursor>) {
        self.get_at(icon, 1.0)
    }

    /// As `get`, with the frames nearest the theme's size times `scale`.
    pub fn get_at(&mut self, icon: CursorIcon, scale: f64) -> (String, Arc<XCursor>) {
        let size = scaled_size(self.settings.size, scale);
        if let Some(found) = self.by_icon(icon, size) {
            return found;
        }
        if icon != CursorIcon::Default
            && let Some(found) = self.by_icon(CursorIcon::Default, size)
        {
            return found;
        }
        let builtin = self.default.get_or_insert_with(|| {
            tracing::warn!("cursor theme {:?} has no default cursor; using the built-in arrow", self.settings.theme);
            Arc::new(XCursor::builtin())
        });
        ("builtin".into(), builtin.clone())
    }

    /// What you look at while travelling.
    fn dot(&mut self, scale: f64) -> (String, Arc<XCursor>) {
        let name = format!("spatil-dot@{scale}");
        let dot = self.cache.entry(name.clone()).or_insert_with(|| Some(Arc::new(XCursor::dot(scale))));
        (name, dot.clone().unwrap_or_else(|| Arc::new(XCursor::dot(scale))))
    }
}

/// The cursor's pixel size on an output of `scale`.
pub fn scaled_size(size: u32, scale: f64) -> u32 {
    ((size as f64 * scale.max(0.5)).round() as u32).max(1)
}

/// What the client asked for, as `choose` needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientCursor {
    Hidden,
    Named(CursorIcon),
    Surface { alive: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorContext {
    /// Familiar's idle flight carries its own cursor.
    pub flight: bool,
    pub touched: bool,
    pub locked: bool,
    pub travelling: bool,
    /// A lock surface has pointer focus; only it may set the cursor while locked.
    pub lock_surface_focused: bool,
    /// Spatil's own context: a drag, a resize, or Familiar's HUD under the pointer.
    pub spatil: Option<CursorIcon>,
    /// A client surface has pointer focus.
    pub client_focused: bool,
    /// A client holds the pointer still; it draws its own view of where it is.
    pub pointer_locked: bool,
    pub client: ClientCursor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Hidden,
    Named(CursorIcon),
    ClientSurface,
    /// Your gaze, while travelling.
    Dot,
}

pub fn choose(ctx: CursorContext) -> Choice {
    if ctx.flight || ctx.touched {
        return Choice::Hidden;
    }
    if ctx.locked {
        return if ctx.lock_surface_focused { client_choice(ctx.client) } else { Choice::Named(CursorIcon::Default) };
    }
    if ctx.travelling {
        return Choice::Dot;
    }
    if ctx.pointer_locked {
        return Choice::Hidden;
    }
    if let Some(icon) = ctx.spatil {
        return Choice::Named(icon);
    }
    if !ctx.client_focused {
        return Choice::Named(CursorIcon::Default);
    }
    client_choice(ctx.client)
}

fn client_choice(client: ClientCursor) -> Choice {
    match client {
        ClientCursor::Hidden => Choice::Hidden,
        ClientCursor::Named(icon) => Choice::Named(icon),
        ClientCursor::Surface { alive: true } => Choice::ClientSurface,
        ClientCursor::Surface { alive: false } => Choice::Named(CursorIcon::Default),
    }
}

/// Familiar's idle flight, in HUD-logical pixels (`familiar/orb.rs`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlightCursor {
    pub pos: (f32, f32),
    pub alpha: f32,
    pub angle: f32,
    pub shrink: f32,
}

pub enum Pixels {
    Theme(Arc<XCursor>, usize),
    Shm(Arc<Vec<u8>>),
    /// A dmabuf cursor: only the GPU has it, so it can only be a HUD quad.
    None,
}

impl Pixels {
    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Pixels::Theme(cursor, i) => Some(&cursor.frames[*i].pixels),
            Pixels::Shm(bytes) => Some(bytes),
            Pixels::None => None,
        }
    }
}

/// One cursor image, ready for the plane or the HUD quad.
pub struct CursorImage {
    pub source: CursorSource,
    /// Identifies the content, so the plane is only rewritten when it changes.
    pub key: String,
    /// In pixels, as the plane takes them.
    pub size: (u32, u32),
    pub hotspot: (i32, i32),
    /// Its pixels per logical unit: drawn in the HUD at `size / scale`.
    pub scale: f64,
    pub pixels: Pixels,
}

impl CursorImage {
    /// Its size and hotspot in logical units.
    pub fn logical(&self) -> ((f32, f32), (f32, f32)) {
        let k = self.scale.max(0.1) as f32;
        let size = (self.size.0 as f32 / k, self.size.1 as f32 / k);
        (size, (self.hotspot.0 as f32 / k, self.hotspot.1 as f32 / k))
    }
}

pub struct CursorRuntime {
    pub theme: CursorTheme,
    /// The last `SeatHandler::cursor_image` request.
    pub client: CursorImageStatus,
    /// Familiar's HUD is under the pointer.
    pub hud_hover: bool,
    /// False while the pointer is outside the nested window.
    pub inside: bool,
    pub flight: Option<FlightCursor>,
    /// A finger touched the screen since the pointer last moved.
    pub touched: bool,
    /// The last committed cursor surface.
    pub surface: Option<SurfaceCursor>,
}

pub struct SurfaceCursor {
    pub id: ObjectId,
    pub size: (u32, u32),
    pub buffer_scale: i32,
    pub pixels: Option<Arc<Vec<u8>>>,
    /// Bumped on every commit, so the plane re-uploads.
    pub serial: u64,
}

impl CursorRuntime {
    pub fn new(settings: CursorSettings) -> Self {
        crate::familiar::launch::set_child_cursor(&settings.theme, settings.size);
        Self {
            theme: CursorTheme::load(settings),
            client: CursorImageStatus::default_named(),
            hud_hover: false,
            inside: true,
            flight: None,
            touched: false,
            surface: None,
        }
    }
}

impl SpatilState {
    pub fn reload_cursor_theme(&mut self, config: &spatil_config::Cursor) {
        let settings = CursorSettings::from_config(config);
        if settings == self.cursor.theme.settings {
            return;
        }
        tracing::info!("cursor theme {:?} at {}px", settings.theme, settings.size);
        crate::familiar::launch::set_child_cursor(&settings.theme, settings.size);
        self.cursor.theme = CursorTheme::load(settings);
        self.wgpu_state.cursor_images.clear();
    }

    /// The output scale the pointer is on.
    fn pointer_scale(&self) -> f64 {
        self.outputs.at(self.pointer_location).map_or(1.0, |s| s.scale)
    }

    fn theme_image(&mut self, icon: CursorIcon, scale: f64) -> CursorImage {
        let (name, cursor) = self.cursor.theme.get_at(icon, scale);
        self.cursor_image_of(name, cursor, scale)
    }

    fn cursor_image_of(&mut self, name: String, cursor: Arc<XCursor>, scale: f64) -> CursorImage {
        let (index, frame) = cursor.frame_at(self.start_time.elapsed().as_millis() as u64);
        let settings = &self.cursor.theme.settings;
        let key = format!("{}/{}/{name}@{index}", settings.theme, scaled_size(settings.size, scale));
        if !self.wgpu_state.cursor_images.contains_key(&key) {
            self.wgpu_state.upload_cursor_image(key.clone(), frame.width, frame.height, &frame.pixels);
        }
        CursorImage {
            source: CursorSource::Theme(key.clone()),
            key,
            size: (frame.width, frame.height),
            hotspot: frame.hotspot,
            scale,
            pixels: Pixels::Theme(cursor.clone(), index),
        }
    }

    fn spatil_cursor(&self) -> Option<CursorIcon> {
        if self.drag.is_some() {
            return Some(CursorIcon::Grabbing);
        }
        if let Some(resize) = self.resize.as_ref().filter(|r| !r.released) {
            return Some(resize.edges.cursor());
        }
        self.cursor.hud_hover.then_some(CursorIcon::Default)
    }

    fn cursor_context(&self) -> CursorContext {
        let focus = self.seat.get_pointer().and_then(|p| p.current_focus());
        let client = match &self.cursor.client {
            CursorImageStatus::Hidden => ClientCursor::Hidden,
            CursorImageStatus::Named(icon) => ClientCursor::Named(*icon),
            CursorImageStatus::Surface(surface) => ClientCursor::Surface { alive: surface.alive() },
        };
        CursorContext {
            flight: self.cursor.flight.is_some(),
            touched: self.cursor.touched,
            locked: self.session_locked(),
            travelling: self.travel.going(),
            lock_surface_focused: focus.as_ref().is_some_and(|f| self.lock_surfaces().contains(f)),
            spatil: self.spatil_cursor(),
            client_focused: focus.is_some(),
            pointer_locked: self.pointer_locked(),
            client,
        }
    }

    /// Runs every tick on both backends: decides the cursor and puts it on the plane or in the HUD.
    pub fn update_cursor(&mut self) {
        if self.screen_off() {
            self.show_hw_cursor(None);
            self.wgpu_state.cursor_draw = None;
            self.wgpu_state.cursor_plane_draw = None;
            return;
        }
        if let Some(flight) = self.cursor.flight {
            self.show_hw_cursor(None);
            self.wgpu_state.cursor_plane_draw = None;
            let hud = self.hud_slot().map_or((Point::default(), 1.0), |s| (s.position.to_f64(), s.scale));
            let image = self.theme_image(CursorIcon::Default, hud.1);
            let k = self.familiar_divisor() as f32;
            let (size, hotspot) = image.logical();
            self.wgpu_state.cursor_draw = (flight.alpha > 0.002).then(|| {
                CursorDraw::posed(
                    image.source,
                    (hud.0.x as f32 + flight.pos.0 * k, hud.0.y as f32 + flight.pos.1 * k),
                    size,
                    hotspot,
                    flight.angle,
                    flight.shrink,
                    flight.alpha,
                )
            });
            return;
        }
        let scale = self.pointer_scale();
        let choice = choose(self.cursor_context());
        let image = match choice {
            Choice::Dot => {
                let (name, dot) = self.cursor.theme.dot(scale);
                Some(self.cursor_image_of(name, dot, scale))
            }
            Choice::Hidden => None,
            Choice::Named(icon) => Some(self.theme_image(icon, scale)),
            Choice::ClientSurface => self.client_cursor_image(),
        };
        let world = image.as_ref().filter(|_| choice != Choice::Dot).and_then(|i| {
            let (size, hotspot) = i.logical();
            self.world_cursor(size, hotspot)
        });
        let on_plane = match world {
            // Leaned or resized: the flat plane can't show it.
            Some((_, false)) => {
                self.show_hw_cursor(None);
                false
            }
            _ => self.show_hw_cursor(image.as_ref()),
        };
        let draw = image.map(|image| match world {
            Some((corners, _)) => CursorDraw { source: image.source, corners, alpha: 1.0 },
            None => {
                let (size, hotspot) = image.logical();
                CursorDraw::upright(image.source, (self.pointer_location.x as f32, self.pointer_location.y as f32), size, hotspot)
            }
        });
        self.wgpu_state.cursor_draw = draw.clone().filter(|_| !on_plane && self.cursor.inside);
        self.wgpu_state.cursor_plane_draw = draw.filter(|_| on_plane);
    }

    /// The cursor laid on what the pointer's ray lands on, as global screen corners, and
    /// whether it looks flat enough for the cursor plane. `None`: draw it flat.
    fn world_cursor(&self, size: (f32, f32), hotspot: (f32, f32)) -> Option<([[f32; 2]; 4], bool)> {
        use crate::renderer::cursor::{FLAT_LEAN_DEG, FLAT_SIZE, depth_factor, lean_basis, project, world_corners};
        use cgmath::{EuclideanSpace, InnerSpace};
        if self.config.cursor.style == spatil_config::CursorStyle::Flat || self.cursor.flight.is_some() {
            return None;
        }
        let contact = self.pointer_contact().filter(|c| c.kind != crate::input::contact::ContactKind::Overlay)?;
        let slot = self.outputs.at(self.pointer_location)?;
        let camera = &slot.camera;
        let (right, up) = camera.screen_axes();
        let (r, u, lean) = lean_basis(contact.normal, -contact.ray.direction, up, right);
        let forward = camera.forward();
        let depth = (contact.point - camera.eye.to_vec()).dot(forward);
        let focal = (camera.target - camera.eye).dot(forward);
        let factor = depth_factor(depth, focal);
        let (w, h) = slot.size();
        let units = crate::input::gestures::units_per_pixel(depth, camera.fovy, h as f32) * factor;
        let vp = camera.build_view_projection_matrix();
        let origin = (slot.position.x as f32, slot.position.y as f32);
        let mut corners = [[0.0; 2]; 4];
        for (out, p) in corners.iter_mut().zip(world_corners(contact.point, r, u, size, hotspot, units)) {
            let [x, y] = project(&vp, p, (w as f32, h as f32))?;
            *out = [x + origin.0, y + origin.1];
        }
        Some((corners, lean < FLAT_LEAN_DEG && (factor - 1.0).abs() < FLAT_SIZE))
    }

    fn client_cursor_image(&mut self) -> Option<CursorImage> {
        let CursorImageStatus::Surface(surface) = &self.cursor.client else { return None };
        let cursor = self.cursor.surface.as_ref().filter(|c| c.id == surface.id())?;
        let hotspot = with_states(surface, |states| {
            states.data_map.get::<CursorImageSurfaceData>().map(|a| a.lock().unwrap().hotspot)
        })
        .unwrap_or_default();
        let k = cursor.buffer_scale.max(1);
        Some(CursorImage {
            source: CursorSource::Surface(cursor.id.clone()),
            key: format!("surface/{:?}/{}", cursor.id, cursor.serial),
            size: cursor.size,
            hotspot: (hotspot.x * k, hotspot.y * k),
            scale: k as f64,
            pixels: cursor.pixels.clone().map_or(Pixels::None, Pixels::Shm),
        })
    }

    /// The client's cursor surface, if it is showing one, for the frame-callback heartbeat.
    pub fn client_cursor_surface(&self) -> Option<WlSurface> {
        match &self.cursor.client {
            CursorImageStatus::Surface(surface) if surface.alive() => Some(surface.clone()),
            _ => None,
        }
    }

    /// A commit on a surface with the cursor role: imported like any surface, with an SHM copy
    /// kept for the plane, and `wl_surface.offset` moving the hotspot. False for other surfaces.
    pub fn commit_cursor_surface(&mut self, surface: &WlSurface) -> bool {
        if get_role(surface) != Some(CURSOR_IMAGE_ROLE) {
            return false;
        }
        let (buffer, buffer_scale) = with_states(surface, |states| {
            let mut guard = states.cached_state.get::<SurfaceAttributes>();
            let attrs = guard.current();
            if let Some(delta) = attrs.buffer_delta.take()
                && let Some(data) = states.data_map.get::<CursorImageSurfaceData>()
            {
                data.lock().unwrap().hotspot -= delta;
            }
            let removed = matches!(attrs.buffer, Some(BufferAssignment::Removed));
            let buffer_scale = attrs.buffer_scale;
            drop(guard);
            let buffer = attached_buffer(states);
            ((buffer.is_some() || removed).then_some(buffer), buffer_scale)
        });
        let id = surface.id();
        let serial = self.cursor.surface.as_ref().map_or(0, |c| c.serial + 1);
        let imported = match buffer {
            Some(Some(buffer)) => self.import_cursor_buffer(&id, &buffer),
            Some(None) => None,
            None => return true,
        };
        if imported.is_none() {
            self.wgpu_state.remove_texture(&id);
        }
        self.cursor.surface = imported.map(|(size, pixels)| SurfaceCursor { id, size, buffer_scale, pixels, serial });
        true
    }

    fn import_cursor_buffer(&mut self, id: &ObjectId, buffer: &WlBuffer) -> Option<((u32, u32), Option<Arc<Vec<u8>>>)> {
        if get_dmabuf(buffer).is_ok() {
            if !self.wgpu_state.attach_dmabuf_texture(id.clone(), &buffer.id()) {
                return None;
            }
            let (_, w, h, _, _) = self.wgpu_state.dmabuf_textures.get(&buffer.id())?;
            return Some(((*w, *h), None));
        }
        let read = with_buffer_contents(buffer, |ptr, len, data| {
            let (w, h, stride, offset) = (data.width as usize, data.height as usize, data.stride as usize, data.offset as usize);
            let opaque = match data.format {
                wl_shm::Format::Argb8888 => false,
                wl_shm::Format::Xrgb8888 => true,
                _ => return None,
            };
            if stride < w * 4 || offset + stride * h > len {
                return None;
            }
            // SAFETY: `ptr` is valid for `len` bytes inside this closure, and the rows read
            // were just bounds-checked against `len`.
            let pool = unsafe { std::slice::from_raw_parts(ptr.add(offset), stride * h) };
            let mut packed = Vec::with_capacity(w * h * 4);
            for row in pool.chunks_exact(stride) {
                packed.extend_from_slice(&row[..w * 4]);
            }
            if opaque {
                packed.chunks_exact_mut(4).for_each(|px| px[3] = 0xFF);
            }
            Some((w as u32, h as u32, packed))
        });
        let (w, h, packed) = read.ok().flatten()?;
        self.wgpu_state.upload_shm_texture(id.clone(), w, h, w * 4, &packed, true);
        Some(((w, h), Some(Arc::new(packed))))
    }

    pub fn cursor_surface_destroyed(&mut self, surface: &WlSurface) {
        if self.cursor.surface.as_ref().is_some_and(|c| c.id == surface.id()) {
            self.wgpu_state.remove_texture(&surface.id());
            self.cursor.surface = None;
        }
    }
}

#[cfg(test)]
#[path = "tests/cursor.rs"]
mod tests;
