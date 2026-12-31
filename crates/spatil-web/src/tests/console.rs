use super::*;
use cgmath::InnerSpace;
use crate::scene::{PaneSpec, Pose, Status};
use spatil_config::SpatilConfig;

fn scene() -> Scene {
    let spec = |title: &str, x: f32| PaneSpec { title: title.into(), w: 0.23, h: 0.16, pos: [x, 0.0, 0.0], pitch: 0.0, yaw: 0.0, pivot: [0.0, -0.5], status: Status::Works, shadow: None, reveal: None, hidden: false, chapter: 0 };
    let pose = Pose { eye: [56.0, 0.484, 1.5], pitch: 0.0, yaw: 0.0, shift: 0.47, fovy: 33.4 };
    let mut s = Scene::new(&SpatilConfig::default(), &[spec("Console", 56.0), spec("Config", 56.4)], pose);
    s.origin = Vector3::new(56.0, 0.0, 0.0);
    s
}

#[test]
fn move_speaks_in_the_chapters_coordinates_and_springs_there() {
    let mut s = scene();
    assert_eq!(run(&mut s, r#"{"command": "move", "window_id": 2, "args": [0.3, 0.1, -0.9]}"#), Reply::Done);
    while s.tick(1000.0 / 60.0) {}
    let at = s.local(1);
    assert!((at - Vector3::new(0.3, 0.1, -0.9)).magnitude() < 1e-5, "{at:?}");
}

#[test]
fn bad_lines_are_errors_not_panics() {
    let mut s = scene();
    assert!(matches!(run(&mut s, "move 2"), Reply::Error(_)));
    assert!(matches!(run(&mut s, r#"{"command": "move", "window_id": 99, "args": [0, 0, 0]}"#), Reply::Error(_)));
    assert!(matches!(run(&mut s, r#"{"command": "move", "window_id": 0, "args": [0, 0, 0]}"#), Reply::Error(_)));
    assert!(matches!(run(&mut s, r#"{"command": "move", "window_id": 1, "args": [0, 0]}"#), Reply::Error(_)));
    assert!(matches!(run(&mut s, r#"{"command": "close", "window_id": 1}"#), Reply::Error(_)));
    assert!(matches!(run(&mut s, r#"{"command": "action", "text": "set_scene nowhere"}"#), Reply::Error(_)));
}

#[test]
fn scene_state_is_the_compositors_event_shape() {
    let mut s = scene();
    let Reply::Event(json) = run(&mut s, r#"{"command": "scene_state"}"#) else { panic!() };
    let event: SpatilEvent = serde_json::from_str(&json).unwrap();
    assert_eq!(event.event, "scene_state");
    let data = event.data.unwrap();
    assert_eq!(data["windows"][1]["title"], "Config");
    assert_eq!(data["windows"][1]["position"][0], 0.4);
    assert_eq!(data["mode"], "strata");
}

#[test]
fn the_scene_actions_are_spatils_own() {
    let mut s = scene();
    assert_eq!(run(&mut s, r#"{"command": "action", "text": "toggle_scene"}"#), Reply::Done);
    assert!(s.is_aether());
    assert_eq!(run(&mut s, r#"{"command": "action", "text": "set_scene strata"}"#), Reply::Done);
    assert!(!s.is_aether());
}

#[test]
fn look_at_and_reset_view_move_the_camera() {
    let mut s = scene();
    run(&mut s, r#"{"command": "look_at", "args": [0.5, 0, -1]}"#);
    while s.tick(16.0) {}
    assert!((s.pose().eye[0] - 56.5).abs() < 1e-3);
    run(&mut s, r#"{"command": "reset_view"}"#);
    while s.tick(16.0) {}
    assert!((s.pose().eye[0] - 56.0).abs() < 1e-3);
}

#[test]
fn spatil_msg_lines_are_the_same_commands_as_json() {
    let mut s = scene();
    assert_eq!(run(&mut s, "spatil msg move 2 0.3 0.1 -0.9"), Reply::Done);
    while s.tick(1000.0 / 60.0) {}
    assert!((s.local(1) - Vector3::new(0.3, 0.1, -0.9)).magnitude() < 1e-5);
    assert_eq!(run(&mut s, "action set_scene aether"), Reply::Done);
    assert!(s.is_aether());
    assert!(matches!(run(&mut s, "say 'hello"), Reply::Error(_)), "an unclosed quote is an error");
}

#[test]
fn a_command_goes_by_its_old_name_too() {
    let sent = |line: &str| command(line).unwrap();
    assert_eq!(sent("familiar_session lock").command, sent("session lock").command);
    assert_eq!(sent(r#"{"command": "familiar_alerts", "text": "clear"}"#).command, "alerts");
    assert_eq!(sent("familiar_nonsense").command, "familiar_nonsense");
}
