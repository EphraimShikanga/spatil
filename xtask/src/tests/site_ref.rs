use super::*;

#[test]
fn placeholders_expand_to_concrete_actions() {
    assert_eq!(expand("focus <left|right>"), ["focus left", "focus right"]);
    assert_eq!(expand("exec <command>"), ["exec x"]);
    assert_eq!(expand("quit"), ["quit"]);
}

#[test]
fn the_starter_config_generates() {
    let files = generate().unwrap();
    let config: Value = serde_json::from_str(&files[0].1).unwrap();
    let sections = config["sections"].as_array().unwrap();
    let strata = sections.iter().find(|s| s["name"] == "scene_graph.strata").unwrap();
    let pitch = strata["keys"].as_array().unwrap().iter().find(|k| k["name"] == "window_pitch").unwrap();
    assert_eq!(pitch["value"], "45.0");
    assert!(!pitch["summary"].as_str().unwrap().is_empty());

    let keys: Value = serde_json::from_str(&files[1].1).unwrap();
    let actions = keys["actions"].as_array().unwrap();
    assert!(actions.iter().any(|a| a["names"][0] == "present"));
    assert!(keys["bindings"].as_array().unwrap().iter().any(|b| b["combo"] == "Super+q" && b["builtin"] == true));
}
