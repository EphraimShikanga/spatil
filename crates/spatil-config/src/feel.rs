//! The times and shades people set to their own taste, each kept within its range.

use crate::SpatilConfig;

/// Replaces every value out of its range with the usual one; one message for each.
pub(crate) fn check(config: &mut SpatilConfig) -> Vec<String> {
    let usual = SpatilConfig::default();
    let wait = config.apps.check();
    let battery = config.battery.check();
    let seeing = config.seeing.check();
    let (input, animation, shell) = (&mut config.input, &mut config.animation, &mut config.shell);
    let (search, timer) = (&mut config.search, &mut config.timer);
    [
        ("[input] tap_ms", &mut input.tap_ms, [150.0, 1000.0], usual.input.tap_ms),
        ("[input] hold_ms", &mut input.hold_ms, [100.0, 1000.0], usual.input.hold_ms),
        ("[input] choice_dim", &mut input.choice_dim, [0.0, 0.8], usual.input.choice_dim),
        ("[input] volume_step", &mut input.volume_step, [1.0, 20.0], usual.input.volume_step),
        ("[animation] travel_ms", &mut animation.travel_ms, [150.0, 1500.0], usual.animation.travel_ms),
        ("[animation] drawer_ms", &mut animation.drawer_ms, [150.0, 1500.0], usual.animation.drawer_ms),
        ("[shell] drawer_dim", &mut shell.drawer_dim, [0.0, 0.9], usual.shell.drawer_dim),
        ("[shell] hint_ms", &mut shell.hint_ms, [1000.0, 10000.0], usual.shell.hint_ms),
        ("[shell] label_ms", &mut shell.label_ms, [150.0, 3000.0], usual.shell.label_ms),
        ("[search] remember_days", &mut search.remember_days, [0.0, 365.0], usual.search.remember_days),
        ("[timer] line_width", &mut timer.line_width, [2.0, 6.0], usual.timer.line_width),
    ]
    .into_iter()
    .filter(|(_, value, [low, high], _)| !(low..=high).contains(&&**value))
    .map(|(name, value, [low, high], usual)| {
        let bad = std::mem::replace(value, usual);
        format!("{name} = {bad}: expected a number from {low} to {high}; using {usual}")
    })
    .chain(wait)
    .chain(battery)
    .chain(seeing)
    .collect()
}

#[cfg(test)]
#[path = "tests/feel.rs"]
mod tests;
