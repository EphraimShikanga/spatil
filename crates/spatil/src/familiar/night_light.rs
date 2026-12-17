//! Night light: a blackbody colour-temperature multiplier in linear light, eased on a spring.

use spatil_hud::motion::spring_step;

use crate::state::SpatilState;

pub const NEUTRAL_K: f32 = 6500.0;
pub const MIN_K: f32 = 1000.0;
/// Critically damped (c = 2·√k, ω = 7.5/s): half way at 0.22 s, settled at about 1 s, no overshoot.
pub const STIFFNESS: f32 = 56.25;
pub const DAMPING: f32 = 15.0;
/// Under one 8-bit sRGB step for every channel value the multiplier can take.
const SETTLE: f32 = 1.0 / 512.0;
/// Per second: the value would move less than `SETTLE` in the spring's time constant.
const SETTLE_SPEED: f32 = SETTLE * 7.5;

/// Tanner Helland's fit to the Planckian locus: gamma-encoded sRGB in 0..=1.
pub fn helland_srgb(kelvin: f32) -> [f32; 3] {
    let t = kelvin as f64 / 100.0;
    let r = if t <= 66.0 { 255.0 } else { 329.698727446 * (t - 60.0).powf(-0.1332047592) };
    let g = if t <= 66.0 {
        99.4708025861 * t.ln() - 161.1195681661
    } else {
        288.1221695283 * (t - 60.0).powf(-0.0755148492)
    };
    let b = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.5177312231 * (t - 10.0).ln() - 305.0447927307
    };
    [r, g, b].map(|c| (c.clamp(0.0, 255.0) / 255.0) as f32)
}

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// The linear-light RGB multiplier for `kelvin`, normalised so 6500 K is exactly (1, 1, 1).
pub fn multiplier(kelvin: f32) -> [f32; 3] {
    let kelvin = if kelvin.is_finite() { kelvin.clamp(MIN_K, NEUTRAL_K) } else { NEUTRAL_K };
    let white = helland_srgb(NEUTRAL_K).map(srgb_to_linear);
    let rgb = helland_srgb(kelvin).map(srgb_to_linear);
    [0, 1, 2].map(|i| (rgb[i] / white[i]).clamp(0.0, 1.0))
}

/// An 8-bit sRGB pixel for something drawn outside the composite (the DRM cursor plane).
pub fn tint_srgb8(white: [u8; 3], mult: [f32; 3]) -> [u8; 3] {
    [0, 1, 2].map(|i| {
        let lin = srgb_to_linear(white[i] as f32 / 255.0) * mult[i];
        (linear_to_srgb(lin) * 255.0).round() as u8
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct NightLight {
    pub enabled: bool,
    pub temperature: f32,
    current: [f32; 3],
    velocity: [f32; 3],
}

impl NightLight {
    /// Starts settled, so a session that boots with night light on is warm from the first frame.
    pub fn new(enabled: bool, temperature: f32) -> Self {
        let mut light = Self { enabled, temperature, current: [1.0; 3], velocity: [0.0; 3] };
        light.current = light.target();
        light
    }

    pub fn target(&self) -> [f32; 3] {
        if self.enabled { multiplier(self.temperature) } else { [1.0; 3] }
    }

    pub fn current(&self) -> [f32; 3] {
        self.current
    }

    pub fn settled(&self) -> bool {
        let target = self.target();
        (0..3).all(|i| (self.current[i] - target[i]).abs() < SETTLE && self.velocity[i].abs() < SETTLE_SPEED)
    }

    /// Whether the composite needs the multiply pass at all.
    pub fn active(&self) -> bool {
        self.current.iter().any(|c| *c < 1.0 - SETTLE)
    }

    pub fn tick(&mut self, dt_ms: f32) {
        let target = self.target();
        if !self.settled() {
            let dt = dt_ms.clamp(0.0, 50.0) / 1000.0;
            for i in 0..3 {
                let (v, vel) = spring_step(self.current[i], self.velocity[i], target[i], STIFFNESS, DAMPING, dt);
                self.current[i] = v.clamp(0.0, 1.0);
                self.velocity[i] = vel;
            }
        }
        if self.settled() {
            self.current = target;
            self.velocity = [0.0; 3];
        }
    }
}

impl SpatilState {
    /// The quick toggle and IPC `night_light`.
    pub fn set_night_light(&mut self, on: bool) {
        self.night_light.enabled = on;
        self.card.night_light = on;
    }

    /// A reload applies `enabled` only when it changed, so the quick toggle survives other edits.
    pub fn apply_night_light_config(&mut self, old: &spatil_config::NightLightConfig, new: &spatil_config::NightLightConfig) {
        if old.enabled != new.enabled {
            self.set_night_light(new.enabled);
        }
        self.night_light.temperature = new.temperature;
    }

    pub fn tick_night_light(&mut self, dt_ms: f32) {
        self.night_light.tick(dt_ms);
        self.wgpu_state.night_light = self.night_light.current();
    }

    pub fn night_light_report(&self) -> serde_json::Value {
        let light = &self.night_light;
        serde_json::json!({
            "enabled": light.enabled,
            "temperature": light.temperature,
            "target": light.target(),
            "current": light.current(),
            "settled": light.settled(),
            "drawn": self.wgpu_state.last_frame.night_light,
        })
    }
}

#[cfg(test)]
#[path = "../tests/familiar/night_light.rs"]
mod tests;
