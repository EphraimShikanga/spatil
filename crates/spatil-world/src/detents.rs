//! Depths a pushed window pauses at.

/// Depths closer than this count as the same.
pub const DETENT_EPS: f32 = 1e-4;

/// Moves a depth `from` by `step`, stopping at each of `stops` until `hold` more push has
/// gathered there. `held` is that gathered push while sitting at a stop.
pub fn through_detents(from: f32, step: f32, stops: &[f32], held: &mut Option<f32>, hold: f32) -> f32 {
    let mut at = from;
    let mut rest = step;
    if let Some(gathered) = held.as_mut() {
        *gathered += step;
        if gathered.abs() < hold {
            return at;
        }
        rest = *gathered - hold * gathered.signum();
        *held = None;
    }
    loop {
        if rest == 0.0 {
            return at;
        }
        let ahead = |s: &f32| (s - at) * rest.signum() > DETENT_EPS && (s - at).abs() <= rest.abs();
        let Some(stop) = stops.iter().copied().filter(ahead).min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs())) else {
            return at + rest;
        };
        rest -= stop - at;
        at = stop;
        if rest.abs() < hold {
            *held = Some(rest);
            return at;
        }
        rest -= hold * rest.signum();
    }
}

#[cfg(test)]
#[path = "tests/detents.rs"]
mod tests;
