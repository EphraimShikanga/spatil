use super::*;
use crate::{Action, SpatilConfig};

const OLD: &str = r#"
[input]
orbit_speed = 0.005
present_fill = 0.8
backdrop_dim = 0.3
invert_scroll_zoom = true
[animation]
present_ms = 100
[scene_graph]
minimize_depth = 2.0
[cursor]
style = "world"
[scene_graph.strata]
window_pitch = 45.0
[scene_graph.aether]
parallax_enabled = "nonsense"
[keybindings]
"Super+Shift+h" = "pan left"
"Super+equal" = "zoom in"
"Super+space" = "present"
"Super+q" = "close_window"
"#;

#[test]
fn each_removed_setting_is_named_once_and_the_rest_still_loads() {
    let table: Table = OLD.parse().unwrap();
    let warnings = warnings(&table);
    assert_eq!(warnings.len(), 9, "{warnings:?}");
    for key in ["orbit_speed", "invert_scroll_zoom", "style", "window_pitch", "parallax_enabled", "present_fill", "backdrop_dim", "present_ms", "minimize_depth"] {
        assert_eq!(warnings.iter().filter(|w| w.contains(&format!("{key}:"))).count(), 1, "{key}");
    }
    let config: SpatilConfig = Value::Table(table).try_into().unwrap();
    let mut bound = config.compile_keybindings();
    bound.retain(|_, action| !matches!(action, Action::AppDrawer | Action::Magnifier(_)));
    assert_eq!(bound.into_values().collect::<Vec<_>>(), vec![Action::CloseWindow]);
}

#[test]
fn nothing_the_example_config_uses_was_removed() {
    let example: Table = include_str!("../../../../assets/spatil.toml").parse().unwrap();
    assert_eq!(warnings(&example), Vec::<String>::new());
    for binding in example["keybindings"].as_table().unwrap().values() {
        assert_eq!(action(binding.as_str().unwrap()), None);
    }
}

#[test]
fn removed_actions_say_what_replaced_them() {
    for old in ["pan left", "orbit right", "zoom in", "tilt up", "next_village", "prev_village", "village 3", "present", "dismiss"] {
        assert!(action(old).is_some() && Action::parse(old).is_none(), "{old}");
    }
    assert_eq!(action("look up"), None);
}
