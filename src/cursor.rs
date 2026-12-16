//! Cursor themes, which cursor is shown, and where it is drawn.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use smithay::input::pointer::{CursorIcon, CursorImageStatus, CursorImageSurfaceData};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::IsAlive;
use smithay::wayland::compositor::{BufferAssignment, SurfaceAttributes, get_role, with_states};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::seat::CURSOR_IMAGE_ROLE;
use smithay::wayland::shm::with_buffer_contents;
use xcursor::parser::Image;

use crate::renderer::cursor::{CursorDraw, CursorSource};
use crate::state::SpatilState;

pub const DEFAULT_THEME: &str = "default";
pub const DEFAULT_SIZE: u32 = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorSettings {
    pub theme: String,
    pub size: u32,
}

impl CursorSettings {
    pub fn resolve(config: &crate::config::Cursor, env_theme: Option<&str>, env_size: Option<&str>) -> Self {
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
    pub fn from_config(config: &crate::config::Cursor) -> Self {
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

    fn by_name(&mut self, name: &str) -> Option<Arc<XCursor>> {
        let (loader, size) = (&self.loader, self.settings.size);
        self.cache
            .entry(name.to_string())
            .or_insert_with(|| loader(name).and_then(|images| XCursor::from_images(images, size)).map(Arc::new))
            .clone()
    }

    fn by_icon(&mut self, icon: CursorIcon) -> Option<(String, Arc<XCursor>)> {
        std::iter::once(icon.name())
            .chain(icon.alt_names().iter().copied())
            .find_map(|name| self.by_name(name).map(|c| (name.to_string(), c)))
    }

    /// The theme's cursor for `icon`, with its file name; "default" when the theme has none,
    /// and the built-in arrow when there is no theme at all.
    pub fn get(&mut self, icon: CursorIcon) -> (String, Arc<XCursor>) {
        if let Some(found) = self.by_icon(icon) {
            return found;
        }
        if icon != CursorIcon::Default
            && let Some(found) = self.by_icon(CursorIcon::Default)
        {
            return found;
        }
        let builtin = self.default.get_or_insert_with(|| {
            tracing::warn!("cursor theme {:?} has no default cursor; using the built-in arrow", self.settings.theme);
            Arc::new(XCursor::builtin())
        });
        ("builtin".into(), builtin.clone())
    }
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
}

pub fn choose(ctx: CursorContext) -> Choice {
    if ctx.flight || ctx.touched {
        return Choice::Hidden;
    }
    if ctx.locked {
        return if ctx.lock_surface_focused { client_choice(ctx.client) } else { Choice::Named(CursorIcon::Default) };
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
    pub size: (u32, u32),
    pub hotspot: (i32, i32),
    pub pixels: Pixels,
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
    pub fn reload_cursor_theme(&mut self, config: &crate::config::Cursor) {
        let settings = CursorSettings::from_config(config);
        if settings == self.cursor.theme.settings {
            return;
        }
        tracing::info!("cursor theme {:?} at {}px", settings.theme, settings.size);
        crate::familiar::launch::set_child_cursor(&settings.theme, settings.size);
        self.cursor.theme = CursorTheme::load(settings);
        self.wgpu_state.cursor_images.clear();
    }

    fn theme_image(&mut self, icon: CursorIcon) -> CursorImage {
        let (name, cursor) = self.cursor.theme.get(icon);
        let (index, frame) = cursor.frame_at(self.start_time.elapsed().as_millis() as u64);
        let settings = &self.cursor.theme.settings;
        let key = format!("{}/{}/{name}@{index}", settings.theme, settings.size);
        if !self.wgpu_state.cursor_images.contains_key(&key) {
            self.wgpu_state.upload_cursor_image(key.clone(), frame.width, frame.height, &frame.pixels);
        }
        CursorImage {
            source: CursorSource::Theme(key.clone()),
            key,
            size: (frame.width, frame.height),
            hotspot: frame.hotspot,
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
            lock_surface_focused: focus.as_ref().is_some_and(|f| self.lock_surfaces().contains(f)),
            spatil: self.spatil_cursor(),
            client_focused: focus.is_some(),
            pointer_locked: self.pointer_locked(),
            client,
        }
    }

    /// Runs every tick on both backends: decides the cursor and puts it on the plane or in the HUD.
    pub fn update_cursor(&mut self) {
        if let Some(flight) = self.cursor.flight {
            self.show_hw_cursor(None);
            self.wgpu_state.cursor_plane_draw = None;
            let image = self.theme_image(CursorIcon::Default);
            let k = self.wgpu_state.hud.scale;
            self.wgpu_state.cursor_draw = (flight.alpha > 0.002).then(|| {
                CursorDraw::posed(
                    image.source,
                    (flight.pos.0 * k, flight.pos.1 * k),
                    (image.size.0 as f32, image.size.1 as f32),
                    (image.hotspot.0 as f32, image.hotspot.1 as f32),
                    flight.angle,
                    flight.shrink,
                    flight.alpha,
                )
            });
            return;
        }
        let image = match choose(self.cursor_context()) {
            Choice::Hidden => None,
            Choice::Named(icon) => Some(self.theme_image(icon)),
            Choice::ClientSurface => self.client_cursor_image(),
        };
        let on_plane = self.show_hw_cursor(image.as_ref());
        let draw = image.map(|image| {
            CursorDraw::upright(
                image.source,
                (self.pointer_location.x as f32, self.pointer_location.y as f32),
                (image.size.0 as f32, image.size.1 as f32),
                (image.hotspot.0 as f32, image.hotspot.1 as f32),
            )
        });
        self.wgpu_state.cursor_draw = draw.clone().filter(|_| !on_plane && self.cursor.inside);
        self.wgpu_state.cursor_plane_draw = draw.filter(|_| on_plane);
    }

    fn client_cursor_image(&mut self) -> Option<CursorImage> {
        let CursorImageStatus::Surface(surface) = &self.cursor.client else { return None };
        let cursor = self.cursor.surface.as_ref().filter(|c| c.id == surface.id())?;
        let hotspot = with_states(surface, |states| {
            states.data_map.get::<CursorImageSurfaceData>().map(|a| a.lock().unwrap().hotspot)
        })
        .unwrap_or_default();
        Some(CursorImage {
            source: CursorSource::Surface(cursor.id.clone()),
            key: format!("surface/{:?}/{}", cursor.id, cursor.serial),
            size: cursor.size,
            hotspot: (hotspot.x, hotspot.y),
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
        let buffer = with_states(surface, |states| {
            let mut attrs = states.cached_state.get::<SurfaceAttributes>();
            let attrs = attrs.current();
            if let Some(delta) = attrs.buffer_delta.take()
                && let Some(data) = states.data_map.get::<CursorImageSurfaceData>()
            {
                data.lock().unwrap().hotspot -= delta;
            }
            match &attrs.buffer {
                Some(BufferAssignment::NewBuffer(buffer)) => Some(Some(buffer.clone())),
                Some(BufferAssignment::Removed) => Some(None),
                None => None,
            }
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
        self.cursor.surface = imported.map(|(size, pixels)| SurfaceCursor { id, size, pixels, serial });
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
mod tests {
    use super::*;
    use crate::config::Cursor;

    fn image(size: u32, delay: u32, tag: u8) -> Image {
        Image {
            size,
            width: size,
            height: size,
            xhot: 1,
            yhot: 2,
            delay,
            pixels_rgba: vec![tag; (size * size * 4) as usize],
            pixels_argb: vec![],
        }
    }

    fn theme(names: &'static [&'static str]) -> CursorTheme {
        let settings = CursorSettings { theme: "test".into(), size: 24 };
        CursorTheme::with_loader(
            settings,
            Box::new(move |name| names.contains(&name).then(|| vec![image(24, 0, name.len() as u8)])),
        )
    }

    #[test]
    fn settings_prefer_config_then_environment_then_default() {
        let set = Cursor { theme: "Bibata".into(), size: 48 };
        let unset = Cursor::default();
        assert_eq!(
            CursorSettings::resolve(&set, Some("Adwaita"), Some("32")),
            CursorSettings { theme: "Bibata".into(), size: 48 }
        );
        assert_eq!(
            CursorSettings::resolve(&unset, Some("Adwaita"), Some("32")),
            CursorSettings { theme: "Adwaita".into(), size: 32 }
        );
        assert_eq!(
            CursorSettings::resolve(&unset, None, Some("not a number")),
            CursorSettings { theme: "default".into(), size: 24 }
        );
        assert_eq!(CursorSettings::resolve(&unset, Some("  "), Some("0")).size, 24);
    }

    #[test]
    fn a_name_is_found_directly_or_by_its_alternatives() {
        let mut t = theme(&["text", "default"]);
        assert_eq!(t.get(CursorIcon::Text).0, "text");
        let mut legacy = theme(&["xterm", "left_ptr"]);
        assert_eq!(legacy.get(CursorIcon::Text).0, "xterm", "an alt name");
        assert_eq!(legacy.get(CursorIcon::Default).0, "left_ptr", "default's own alt name");
    }

    #[test]
    fn an_unknown_name_falls_back_to_default_then_the_builtin_arrow() {
        let mut t = theme(&["default"]);
        assert_eq!(t.get(CursorIcon::Wait).0, "default");
        let mut none = theme(&[]);
        let (name, cursor) = none.get(CursorIcon::Wait);
        assert_eq!(name, "builtin");
        assert_eq!(*cursor, XCursor::builtin());
    }

    #[test]
    fn the_frames_nearest_the_size_are_kept() {
        let images = vec![image(24, 10, 1), image(32, 10, 2), image(48, 10, 3), image(32, 10, 4)];
        let cursor = XCursor::from_images(images, 36).unwrap();
        assert_eq!(cursor.frames.len(), 2);
        assert!(cursor.frames.iter().all(|f| f.width == 32));
        assert_eq!(cursor.frames[0].hotspot, (1, 2));
        assert!(XCursor::from_images(vec![], 24).is_none());
    }

    #[test]
    fn animation_follows_each_frames_delay_and_loops() {
        let cursor = XCursor::from_images(vec![image(24, 100, 1), image(24, 50, 2), image(24, 200, 3)], 24).unwrap();
        assert!(cursor.is_animated());
        assert_eq!(cursor.frame_at(0).0, 0);
        assert_eq!(cursor.frame_at(99).0, 0);
        assert_eq!(cursor.frame_at(100).0, 1);
        assert_eq!(cursor.frame_at(149).0, 1);
        assert_eq!(cursor.frame_at(150).0, 2);
        assert_eq!(cursor.frame_at(350).0, 0, "the cycle is 350 ms");
        let still = XCursor::from_images(vec![image(24, 0, 1)], 24).unwrap();
        assert_eq!(still.frame_at(12345).0, 0);
    }

    fn ctx(client: ClientCursor) -> CursorContext {
        CursorContext {
            flight: false,
            touched: false,
            locked: false,
            lock_surface_focused: false,
            spatil: None,
            client_focused: true,
            pointer_locked: false,
            client,
        }
    }

    #[test]
    fn the_client_decides_over_its_own_surface() {
        assert_eq!(choose(ctx(ClientCursor::Hidden)), Choice::Hidden);
        assert_eq!(choose(ctx(ClientCursor::Named(CursorIcon::Text))), Choice::Named(CursorIcon::Text));
        assert_eq!(choose(ctx(ClientCursor::Surface { alive: true })), Choice::ClientSurface);
        assert_eq!(
            choose(ctx(ClientCursor::Surface { alive: false })),
            Choice::Named(CursorIcon::Default),
            "a destroyed cursor surface"
        );
    }

    #[test]
    fn spatil_contexts_override_the_client() {
        let over_hud = CursorContext { spatil: Some(CursorIcon::Default), ..ctx(ClientCursor::Hidden) };
        assert_eq!(choose(over_hud), Choice::Named(CursorIcon::Default));
        let dragging = CursorContext { spatil: Some(CursorIcon::Grabbing), ..ctx(ClientCursor::Named(CursorIcon::Text)) };
        assert_eq!(choose(dragging), Choice::Named(CursorIcon::Grabbing));
        let empty_world = CursorContext { client_focused: false, ..ctx(ClientCursor::Hidden) };
        assert_eq!(choose(empty_world), Choice::Named(CursorIcon::Default));
    }

    #[test]
    fn the_flight_hides_everything() {
        let flying = CursorContext { flight: true, spatil: Some(CursorIcon::Grabbing), ..ctx(ClientCursor::Surface { alive: true }) };
        assert_eq!(choose(flying), Choice::Hidden);
    }

    #[test]
    fn a_touch_hides_the_cursor_until_the_pointer_moves() {
        let touched = CursorContext { touched: true, spatil: Some(CursorIcon::Grabbing), ..ctx(ClientCursor::Named(CursorIcon::Text)) };
        assert_eq!(choose(touched), Choice::Hidden);
        assert_eq!(choose(CursorContext { locked: true, ..touched }), Choice::Hidden);
        assert_eq!(choose(CursorContext { touched: false, ..touched }), Choice::Named(CursorIcon::Grabbing));
    }

    #[test]
    fn locked_only_a_lock_surface_sets_the_cursor() {
        let locked = CursorContext { locked: true, spatil: Some(CursorIcon::Grabbing), ..ctx(ClientCursor::Hidden) };
        assert_eq!(choose(locked), Choice::Named(CursorIcon::Default), "a stale client request is ignored");
        let on_locker = CursorContext { lock_surface_focused: true, ..locked };
        assert_eq!(choose(on_locker), Choice::Hidden, "the locker may hide it");
    }

    #[test]
    fn a_pointer_lock_hides_the_cursor() {
        let locked = CursorContext { pointer_locked: true, ..ctx(ClientCursor::Named(CursorIcon::Default)) };
        assert_eq!(choose(locked), Choice::Hidden);
        let session = CursorContext { locked: true, ..locked };
        assert_eq!(choose(session), Choice::Named(CursorIcon::Default), "the session lock decides first");
    }
}
