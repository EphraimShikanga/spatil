use super::*;

#[test]
fn placeholders_expand_to_concrete_actions() {
    assert_eq!(expand("focus <left|right>"), ["focus left", "focus right"]);
    assert_eq!(expand("exec <command>"), ["exec x"]);
    assert_eq!(expand("workspace <number>"), ["workspace 1"]);
    assert_eq!(expand("quit"), ["quit"]);
}

#[test]
fn the_starter_config_generates() {
    let files = generate().unwrap();
    let config: Value = serde_json::from_str(&files[0].1).unwrap();
    let sections = config["sections"].as_array().unwrap();
    let strata = sections.iter().find(|s| s["name"] == "scene_graph.strata").unwrap();
    let fog = strata["keys"].as_array().unwrap().iter().find(|k| k["name"] == "fog_density").unwrap();
    assert_eq!(fog["value"], "0.15");
    assert!(!fog["summary"].as_str().unwrap().is_empty());

    let keys: Value = serde_json::from_str(&files[1].1).unwrap();
    let actions = keys["actions"].as_array().unwrap();
    assert!(actions.iter().any(|a| a["names"][0] == "toggle_group"));
    assert!(keys["bindings"].as_array().unwrap().iter().any(|b| b["combo"] == "Super+q" && b["builtin"] == true));
}

#[test]
fn the_protocol_list_follows_the_states_spatil_creates() {
    let source = "let a = ShmState::new::<Self>(&dh);\nlet b = smithay::wayland::viewporter::ViewporterState::new::<Self>(&dh);".to_string();
    let json = protocols_json(&[source]).unwrap();
    let globals: Vec<&str> = json["protocols"].as_array().unwrap().iter().flat_map(|p| p["globals"].as_array().unwrap()).map(|g| g.as_str().unwrap()).collect();
    assert_eq!(globals, ["wl_shm", "wp_viewporter"]);
}

#[test]
fn a_protocol_state_nobody_described_fails() {
    let err = protocols_json(&["TearingControlState::new::<Self>(&dh)".to_string()]).unwrap_err();
    assert!(err.contains("TearingControlState"), "{err}");
}

#[test]
fn the_real_compositor_advertises_the_core() {
    let json = protocols_json(&compositor_sources().unwrap()).unwrap();
    let text = json.to_string();
    for core in ["wl_compositor", "xdg_wm_base", "zwlr_layer_shell_v1", "zwp_linux_dmabuf_v1"] {
        assert!(text.contains(core), "{core}");
    }
}

#[test]
fn every_ipc_example_is_sent_as_its_json() {
    let json = ipc_json();
    for g in json["groups"].as_array().unwrap() {
        for c in g["commands"].as_array().unwrap() {
            assert!(c["example"].as_str().unwrap().starts_with("spatil msg "));
            assert_eq!(spatil_ipc::catalogue::command(c["json"]["command"].as_str().unwrap()).unwrap().name, c["name"]);
        }
    }
}
