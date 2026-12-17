use super::*;
use spatil_config::SpatilConfig;

fn scene() -> Scene {
    Scene::new(&SpatilConfig::default())
}

#[test]
fn move_springs_a_pane_to_its_goal_and_settles() {
    let mut s = scene();
    assert_eq!(run(&mut s, r#"{"command": "move", "window_id": 2, "args": [0.3, 0.1, -0.9]}"#), Reply::Done);
    let mut frames = 0;
    while s.tick(1000.0 / 60.0) {
        frames += 1;
        assert!(frames < 600, "the spring never settled");
    }
    let pane = s.panes.iter().find(|p| p.id == 2).unwrap();
    assert_eq!((pane.pos.x, pane.pos.y, pane.pos.z), (0.3, 0.1, -0.9));
}

#[test]
fn bad_lines_are_errors_not_panics() {
    let mut s = scene();
    assert!(matches!(run(&mut s, "move 2"), Reply::Error(_)));
    assert!(matches!(run(&mut s, r#"{"command": "move", "window_id": 99, "args": [0, 0, 0]}"#), Reply::Error(_)));
    assert!(matches!(run(&mut s, r#"{"command": "move", "window_id": 1, "args": [0, 0]}"#), Reply::Error(_)));
    assert!(matches!(run(&mut s, r#"{"command": "close", "window_id": 1}"#), Reply::Error(_)));
}

#[test]
fn scene_state_is_the_compositors_event_shape() {
    let mut s = scene();
    let Reply::Event(json) = run(&mut s, r#"{"command": "scene_state"}"#) else { panic!() };
    let event: SpatilEvent = serde_json::from_str(&json).unwrap();
    assert_eq!(event.event, "scene_state");
    assert_eq!(event.data.unwrap()["windows"].as_array().unwrap().len(), 5);
}

#[test]
fn look_at_and_reset_view_move_the_camera_target() {
    let mut s = scene();
    run(&mut s, r#"{"command": "look_at", "args": [0.5, 0, -1]}"#);
    while s.tick(16.0) {}
    assert!((s.camera(1.6).target.x - 0.5).abs() < 1e-4);
    run(&mut s, r#"{"command": "reset_view"}"#);
    while s.tick(16.0) {}
    assert!(s.camera(1.6).target.x.abs() < 1e-4);
}
