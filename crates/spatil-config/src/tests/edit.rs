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

#[test]
fn an_output_entry_is_edited_in_place_or_appended() {
    let text = "[[output]]\nmatch = \"eDP-1\"\nscale = 1.5   # the panel\n\n[[output]]\nmatch = \"DP-1\"\n";
    let out = set_in_array(text, "output", Some(0), &[], "scale", 2.0.into()).unwrap();
    assert!(out.contains("scale = 2.0   # the panel"), "{out}");
    let pos = toml_edit::Array::from_iter([1920i64, 0]);
    let out = set_in_array(&out, "output", Some(1), &[], "position", pos.clone().into()).unwrap();
    assert!(out.contains("match = \"DP-1\"\nposition = [1920, 0]"), "{out}");
    let out = set_in_array(&out, "output", None, &[("match", "HDMI-A-1".into())], "position", pos.into()).unwrap();
    let parsed: crate::SpatilConfig = toml::from_str(&out).unwrap();
    assert_eq!(parsed.output.len(), 3);
    assert_eq!(parsed.output[2].connector, "HDMI-A-1");
    assert_eq!(parsed.output[2].position, Some([1920, 0]));
    let out = set_in_array("", "output", None, &[("match", "DP-2".into())], "scale", 1.25.into()).unwrap();
    assert_eq!(out.trim(), "[[output]]\nmatch = \"DP-2\"\nscale = 1.25");
    let inline = "output = 3\n";
    assert_eq!(set_in_array(inline, "output", None, &[], "scale", 1.0.into()).unwrap(), inline);
}
