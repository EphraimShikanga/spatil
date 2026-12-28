//! Settings and actions that no longer exist, and what to use instead.

use toml::{Table, Value};

const WALK: &str = "you now look around and walk: see look_speed and walk_speed in [input]";
const BODY: &str = "you stand in the world and walk to where you want to be";
const OPENED: &str = "every window stands upright in a place of its own";
const FILLS: &str = "a window you go to fills the screen, with the world undimmed in the gap round it";

/// Table path, key, and what replaced it.
const SETTINGS: &[(&[&str], &str, &str)] = &[
    (&["input"], "orbit_speed", WALK),
    (&["input"], "pan_speed", WALK),
    (&["input"], "zoom_speed", WALK),
    (&["input"], "invert_scroll_zoom", "it is now called invert_scroll"),
    (&["input"], "move_step", "a window moves by a whole place: see \"move_window\" in [keybindings]"),
    (&["input"], "present_fill", FILLS),
    (&["input"], "backdrop_dim", FILLS),
    (&["animation"], "present_ms", "windows come and go in open_ms"),
    (&["scene_graph"], "minimize_depth", "a minimized window goes back to its place"),
    (&["cursor"], "style", "the cursor is always drawn flat"),
    (&["scene_graph", "strata"], "camera_distance", BODY),
    (&["scene_graph", "strata"], "camera_elevation", BODY),
    (&["scene_graph", "strata"], "camera_orbit", BODY),
    (&["scene_graph", "strata"], "window_pitch", OPENED),
    (&["scene_graph", "strata"], "window_base_y", OPENED),
    (&["scene_graph", "strata"], "window_base_z", OPENED),
    (&["scene_graph", "aether"], "camera_distance", BODY),
    (&["scene_graph", "aether"], "parallax_enabled", "the view no longer leans with the cursor"),
    (&["scene_graph", "aether"], "parallax_strength", "the view no longer leans with the cursor"),
    (&["scene_graph", "aether"], "z_layer_gap", OPENED),
];

/// One message for each removed setting `config` still has.
pub(crate) fn warnings(config: &Table) -> Vec<String> {
    let table = |path: &[&str]| path.iter().try_fold(config, |t, key| t.get(*key).and_then(Value::as_table));
    SETTINGS
        .iter()
        .filter(|(path, key, _)| table(path).is_some_and(|t| t.contains_key(*key)))
        .map(|(path, key, instead)| format!("ignoring [{}] {key}: it was removed; {instead}", path.join(".")))
        .collect()
}

/// What to use instead of a removed action.
pub(crate) fn action(action: &str) -> Option<&'static str> {
    match action.split_whitespace().next()? {
        "pan" | "orbit" => Some("hold the world modifier and move the mouse to look, or press W A S D to walk"),
        "zoom" => Some("use \"step closer\" or \"step back\""),
        "tilt" => Some("use \"look up\" or \"look down\""),
        "present" | "dismiss" => Some("a window you go to fills the screen: use \"toggle_group\" to send it back or bring it forward"),
        "next_village" => Some("it is now called \"next_workspace\""),
        "prev_village" => Some("it is now called \"prev_workspace\""),
        "village" => Some("it is now called \"workspace <number>\""),
        _ => None,
    }
}

#[cfg(test)]
#[path = "tests/removed.rs"]
mod tests;
