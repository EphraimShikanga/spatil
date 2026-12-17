use smithay::reexports::wayland_server::backend::ObjectId;

#[derive(Debug, Clone, PartialEq)]
pub enum CursorSource {
    /// A theme frame uploaded with `WgpuState::upload_cursor_image`.
    Theme(String),
    /// A client's cursor surface, imported like any other surface.
    Surface(ObjectId),
}

/// The cursor as a HUD quad: nested always, on DRM when the plane cannot take it.
#[derive(Debug, Clone, PartialEq)]
pub struct CursorDraw {
    pub source: CursorSource,
    /// Top-left, top-right, bottom-right, bottom-left, in output pixels.
    pub corners: [[f32; 2]; 4],
    pub alpha: f32,
}

impl CursorDraw {
    /// The image of `size` with its `hotspot` on `pos`, turned by `angle` and scaled by `shrink`
    /// about the hotspot.
    pub fn posed(
        source: CursorSource,
        pos: (f32, f32),
        size: (f32, f32),
        hotspot: (f32, f32),
        angle: f32,
        shrink: f32,
        alpha: f32,
    ) -> Self {
        let (s, c) = angle.sin_cos();
        let corner = |u: f32, v: f32| {
            let x = (u * size.0 - hotspot.0) * shrink;
            let y = (v * size.1 - hotspot.1) * shrink;
            [pos.0 + x * c + y * s, pos.1 - x * s + y * c]
        };
        Self {
            source,
            corners: [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)],
            alpha,
        }
    }

    pub fn upright(source: CursorSource, pos: (f32, f32), size: (f32, f32), hotspot: (f32, f32)) -> Self {
        Self::posed(source, pos, size, hotspot, 0.0, 1.0, 1.0)
    }
}

#[cfg(test)]
#[path = "../tests/renderer/cursor.rs"]
mod tests;
