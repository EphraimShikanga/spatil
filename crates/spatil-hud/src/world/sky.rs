//! Worlds: Tidewater's sky by the hour.

use cgmath::{InnerSpace, Vector3};

/// The sky at an hour, in sRGB (the shader shades in sRGB, as the Tidewater design does, and
/// converts once at the end): its zenith and horizon, the light's colour and direction, how
/// tight the sun's disc is and how wide its glow, and how much of the night shows (stars).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sky {
    pub zenith: [f32; 3],
    pub horizon: [f32; 3],
    pub light: [f32; 3],
    pub sun: [f32; 3],
    pub disc: f32,
    pub glow: f32,
    pub night: f32,
    /// How far through its arc the sun or the moon is, 0..1, and which of them is up.
    pub along: f32,
    pub moon: bool,
}

impl Sky {
    /// The same sky with its light on an arc a fixed camera can see: azimuths and the height of
    /// its top in radians, looking down -z, rising at `from` and setting at `to`.
    pub fn on_arc(mut self, from: f32, to: f32, top: f32) -> Self {
        let azimuth = from + (to - from) * self.along;
        // Its ends are under the horizon, so it rises out of the water and sinks into it.
        let height = (self.along * std::f32::consts::PI).sin() * (top + SUNK) - SUNK;
        self.sun = [azimuth.sin() * height.cos(), height.sin(), -azimuth.cos() * height.cos()];
        self
    }
}

/// How far under the horizon an arc begins and ends, radians.
const SUNK: f32 = 0.03;

/// Tidewater's palette: from each hour, the zenith, horizon and light it eases towards the next.
const KEYS: [(f32, u32, u32, u32); 10] = [
    (0.0, 0x04060c, 0x0c1424, 0x8fa6cc),
    (5.0, 0x060a16, 0x141c33, 0x8fa6cc),
    (6.2, 0x1a2140, 0xb06a50, 0xffb27a),
    (7.5, 0x20406a, 0xc99a7a, 0xffd6a8),
    (10.0, 0x1f4a78, 0x7fa1bd, 0xfff1dc),
    (15.0, 0x1f4a78, 0x86a6c0, 0xfff1dc),
    (17.6, 0x28406a, 0xd08a5c, 0xffbe82),
    (18.8, 0x1a1d3e, 0x8a4f5c, 0xff9a6a),
    (20.0, 0x0a0e1e, 0x232a44, 0x8fa6cc),
    (24.0, 0x04060c, 0x0c1424, 0x8fa6cc),
];

fn rgb(hex: u32) -> [f32; 3] {
    [(hex >> 16) & 0xff, (hex >> 8) & 0xff, hex & 0xff].map(|c| c as f32 / 255.0)
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// The sky at `hour` (any number; it wraps to 0..24).
pub fn sky_at(hour: f32) -> Sky {
    let hour = hour.rem_euclid(24.0);
    let i = KEYS.iter().rposition(|k| k.0 <= hour).unwrap_or(0).min(KEYS.len() - 2);
    let (a, b) = (KEYS[i], KEYS[i + 1]);
    let t = (hour - a.0) / (b.0 - a.0);
    // The sun crosses from 6 to 18; at night the moon takes the opposite arc, dimmer and wider.
    let angle = (hour - 6.0) / 12.0 * std::f32::consts::PI;
    let up = angle.sin() > -0.08;
    let s = if up { 1.0 } else { -1.0 };
    let along = ((if up { hour - 6.0 } else { (hour - 18.0).rem_euclid(24.0) }) / 12.0).clamp(0.0, 1.0);
    let sun = Vector3::new(-angle.cos() * s, angle.sin() * 0.8 * s, -0.9).normalize();
    Sky {
        zenith: lerp(rgb(a.1), rgb(b.1), t),
        horizon: lerp(rgb(a.2), rgb(b.2), t),
        light: lerp(rgb(a.3), rgb(b.3), t),
        sun: sun.into(),
        disc: if up { 600.0 } else { 1400.0 },
        glow: if up { 0.25 } else { 0.08 },
        night: (-angle.sin() * 3.0).clamp(0.0, 1.0),
        along,
        moon: !up,
    }
}

#[cfg(test)]
#[path = "../tests/world/sky.rs"]
mod tests;
