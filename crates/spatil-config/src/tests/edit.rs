use super::*;

#[test]
fn comments_and_layout_survive_an_edit() {
    let text = "# Spatil\n[shell]\n# the orb's corner\nfamiliar_corner = \"bottom_right\"   # or top_left\nidle_ms = 5000\n\n[scene_graph.strata]\nwindow_pitch = 45.0\n";
    let out = set(text, &["shell", "familiar_corner"], "top_left".into()).unwrap();
    assert!(out.contains("# the orb's corner"));
    assert!(out.contains("familiar_corner = \"top_left\"   # or top_left"), "{out}");
    let out = set(&out, &["scene_graph", "strata", "window_pitch"], 30.0.into()).unwrap();
    assert!(out.contains("window_pitch = 30.0"));
    let out = set(&out, &["scene_graph", "mode"], "aether".into()).unwrap();
    assert!(out.contains("mode = \"aether\""));
    assert!(out.starts_with("# Spatil\n[shell]"), "{out}");
    assert_eq!(out.matches("idle_ms = 5000").count(), 1);
}
