//! The page's console: one JSON line in the compositor's wire format, obeyed by the scene.

use cgmath::Vector3;
use spatil_ipc::{SpatilCommand, SpatilEvent};

use crate::scene::Scene;

/// What the console prints for a line: an event the compositor would send, or an error.
#[derive(Debug, PartialEq)]
pub enum Reply {
    Done,
    Event(String),
    Error(String),
}

pub fn run(scene: &mut Scene, line: &str) -> Reply {
    let cmd: SpatilCommand = match serde_json::from_str(line.trim()) {
        Ok(cmd) => cmd,
        Err(err) => return Reply::Error(format!("not a command: {err}")),
    };
    match cmd.command.as_str() {
        "move" => {
            let Some(id) = cmd.window_id else { return Reply::Error("move needs a window_id".into()) };
            let [x, y, z] = cmd.args[..] else { return Reply::Error("move needs 3 args [x,y,z]".into()) };
            match scene.pane_mut(id) {
                Some(pane) => {
                    pane.goal = Vector3::new(x, y, z);
                    Reply::Done
                }
                None => Reply::Error(format!("no window {id}")),
            }
        }
        "look_at" => {
            let [x, y, z] = cmd.args[..] else { return Reply::Error("look_at needs 3 args [x,y,z]".into()) };
            scene.look_at(Vector3::new(x, y, z));
            Reply::Done
        }
        "reset_view" => {
            scene.reset_view();
            Reply::Done
        }
        "scene_state" => {
            let event = SpatilEvent::with_data("scene_state", scene.report());
            Reply::Event(serde_json::to_string(&event).unwrap_or_default())
        }
        other => Reply::Error(format!("this page knows move, look_at, reset_view and scene_state, not {other:?}")),
    }
}

#[cfg(test)]
#[path = "tests/console.rs"]
mod tests;
