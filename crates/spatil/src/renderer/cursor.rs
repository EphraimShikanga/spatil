use cgmath::{InnerSpace, Matrix4, Quaternion, Rad, Rotation, Rotation3, Vector3, Vector4};
use smithay::reexports::wayland_server::backend::ObjectId;

/// The most the cursor leans with a surface, so it still reads as an arrow edge-on.
pub const MAX_LEAN_DEG: f32 = 55.0;
/// Within this lean and size of flat, the cursor looks flat and may use the cursor plane.
pub const FLAT_LEAN_DEG: f32 = 12.0;
pub const FLAT_SIZE: f32 = 0.04;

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

/// The cursor's size against depth: a little bigger near, a little smaller far.
pub fn depth_factor(depth: f32, focal_depth: f32) -> f32 {
    if depth <= 1e-4 || focal_depth <= 1e-4 {
        return 1.0;
    }
    (focal_depth / depth).powf(0.25).clamp(0.8, 1.25)
}

/// The plane the cursor lies in: the surface's `normal`, leaned back toward the eye
/// (`toward_eye`) so it is at most `MAX_LEAN_DEG` off facing it. Its right and up, with up
/// the screen's up laid on that plane, and the lean in degrees.
pub fn lean_basis(normal: Vector3<f32>, toward_eye: Vector3<f32>, screen_up: Vector3<f32>, screen_right: Vector3<f32>) -> (Vector3<f32>, Vector3<f32>, f32) {
    let (n, v) = (normal.normalize(), toward_eye.normalize());
    let lean = n.dot(v).clamp(-1.0, 1.0).acos().to_degrees();
    let n = if lean > MAX_LEAN_DEG {
        let axis = n.cross(v);
        if axis.magnitude2() < 1e-10 {
            v
        } else {
            Quaternion::from_axis_angle(axis.normalize(), Rad((lean - MAX_LEAN_DEG).to_radians())).rotate_vector(n)
        }
    } else {
        n
    };
    let mut up = screen_up - n * screen_up.dot(n);
    if up.magnitude2() < 1e-8 {
        // The screen's up is the normal: lay the screen's right down instead.
        let right = (screen_right - n * screen_right.dot(n)).normalize();
        return (right, n.cross(right), lean.min(MAX_LEAN_DEG));
    }
    up = up.normalize();
    (up.cross(n).normalize(), up, lean.min(MAX_LEAN_DEG))
}

/// The cursor image's corners in the world: top-left, top-right, bottom-right, bottom-left,
/// with the hotspot on `point`. `size` and `hotspot` are logical pixels, `units` world units
/// per logical pixel.
pub fn world_corners(point: Vector3<f32>, right: Vector3<f32>, up: Vector3<f32>, size: (f32, f32), hotspot: (f32, f32), units: f32) -> [Vector3<f32>; 4] {
    let corner = |u: f32, v: f32| point + right * ((u * size.0 - hotspot.0) * units) - up * ((v * size.1 - hotspot.1) * units);
    [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)]
}

/// A world point on an output's screen, in its logical pixels; `None` behind the eye.
pub fn project(view_projection: &Matrix4<f32>, point: Vector3<f32>, size: (f32, f32)) -> Option<[f32; 2]> {
    let clip = view_projection * Vector4::new(point.x, point.y, point.z, 1.0);
    if clip.w <= 1e-5 {
        return None;
    }
    let (x, y) = (clip.x / clip.w, clip.y / clip.w);
    Some([(x + 1.0) * 0.5 * size.0, (1.0 - y) * 0.5 * size.1])
}

#[cfg(test)]
#[path = "../tests/renderer/cursor.rs"]
mod tests;
