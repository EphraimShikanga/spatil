//! Spatial audio: a window's gain, pan and low-pass from where it stands relative to the camera.

use cgmath::{InnerSpace, Vector3};

/// Full volume this close, in world units: about the distance a window is usually viewed from.
pub const REFERENCE: f32 = 4.0;
/// How fast the gain falls past `REFERENCE`, on the inverse-distance model.
pub const ROLLOFF: f32 = 1.0;
/// The low-pass when nothing muffles a source, Hz.
pub const OPEN_HZ: f32 = 20_000.0;
/// What directly behind the listener leaves of `OPEN_HZ`.
const BEHIND: f32 = 0.12;
/// Distance past `REFERENCE`, in multiples of it, that halves the cutoff again.
const AIR: f32 = 4.0;
const LOWEST_HZ: f32 = 400.0;

/// How a source sounds to the listener: its gain (0..1), its pan (-1 left .. 1 right) and the
/// cutoff of its low-pass, Hz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Voice {
    pub gain: f32,
    pub pan: f32,
    pub cutoff_hz: f32,
}

/// The voice of a source at `source`, heard from `eye` facing `forward`.
pub fn voice(eye: Vector3<f32>, forward: Vector3<f32>, source: Vector3<f32>) -> Voice {
    let to = source - eye;
    let d = to.magnitude();
    let gain = REFERENCE / (REFERENCE + ROLLOFF * (d - REFERENCE).max(0.0));
    let flat = |v: Vector3<f32>| Vector3::new(v.x, 0.0, v.z);
    let (ahead, toward) = (flat(forward), flat(to));
    if ahead.magnitude2() < 1e-8 || toward.magnitude2() < 1e-8 {
        return Voice { gain, pan: 0.0, cutoff_hz: OPEN_HZ };
    }
    let (ahead, toward) = (ahead.normalize(), toward.normalize());
    let right = Vector3::new(-ahead.z, 0.0, ahead.x);
    let pan = toward.dot(right).clamp(-1.0, 1.0);
    let behind = (-toward.dot(ahead)).max(0.0);
    let far = 1.0 + (d - REFERENCE).max(0.0) / (AIR * REFERENCE);
    let cutoff_hz = (OPEN_HZ * (1.0 - (1.0 - BEHIND) * behind) / far).max(LOWEST_HZ);
    Voice { gain, pan, cutoff_hz }
}

#[cfg(test)]
#[path = "../tests/world/sound.rs"]
mod tests;
