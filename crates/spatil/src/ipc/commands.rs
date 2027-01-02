use cgmath::Vector3;
use hecs::Entity;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use spatil_ipc::{SpatilCommand, SpatilEvent};

use crate::scene::components::WaylandSurface;
use crate::state::SpatilState;

/// Text an agent sends, as the HUD shows it.
fn agent_text(text: &Option<String>) -> String {
    spatil_services::sanitize::sanitize_to(text.as_deref().unwrap_or(""), 2048)
}

/// A workspace, and the building, floor and place in it if they are given.
fn place_args(args: &[f32]) -> Option<(u32, Option<(u32, u8, u8)>)> {
    match args {
        [village] => Some((*village as u32, None)),
        [village, building, floor, place] if *floor >= 0.0 && *place >= 0.0 => {
            Some((*village as u32, Some((*building as u32, *floor as u8, *place as u8))))
        }
        _ => None,
    }
}

impl SpatilState {
    /// A key or mouse button by its evdev code, as if pressed on a device.
    fn debug_key(&mut self, code: u32, down: bool) {
        use smithay::backend::input::{ButtonState, KeyState};
        const FIRST_BUTTON: u32 = 0x110;
        const XKB_OFFSET: u32 = 8;
        if code >= FIRST_BUTTON {
            self.dispatch_pointer_button(code, if down { ButtonState::Pressed } else { ButtonState::Released });
        } else {
            self.dispatch_key((code + XKB_OFFSET).into(), if down { KeyState::Pressed } else { KeyState::Released });
        }
    }

    pub(super) fn apply_ipc_command(&mut self, mut cmd: SpatilCommand) {
        cmd.command = spatil_config::old_names::command(&cmd.command).to_string();
        match cmd.command.as_str() {
            "move" | "move_cluster" => {
                let Some(window_id) = cmd.window_id else {
                    tracing::warn!("move_cluster needs a window_id; got {cmd:?}");
                    return;
                };
                let [x, y, z] = cmd.args[..] else {
                    tracing::warn!("move_cluster needs 3 args [x,y,z]; got {cmd:?}");
                    return;
                };
                if !self.set_window_transform(window_id, Vector3::new(x, y, z)) {
                    tracing::warn!(window_id, "move_cluster for unknown window_id");
                }
            }
            "place" => {
                let (Some(entity), Some((village, spot))) =
                    (cmd.window_id.and_then(|id| self.entity_for_window_id(id)), place_args(&cmd.args))
                else {
                    tracing::warn!("place needs the window_id of an open window and args [workspace] or [workspace, building, floor, place]; got {cmd:?}");
                    return;
                };
                if self.is_dialog(entity) || !self.settle_in(entity, village, spot) {
                    tracing::warn!("no such place for that window; got {cmd:?}");
                    return;
                }
                self.show_placed(entity);
            }
            "workspace" => match cmd.args[..] {
                [number] if number >= 1.0 => self.go_to_village(number as u32),
                _ => tracing::warn!("workspace needs args [number]; got {cmd:?}"),
            },
            "rename_workspace" => {
                let name = spatil_services::sanitize::sanitize_to(cmd.text.as_deref().unwrap_or(""), 64);
                if !cmd.args.first().is_some_and(|number| self.villages.rename(*number as u32, &name)) {
                    tracing::warn!("rename_workspace needs args [number] of a workspace there is, and text; got {cmd:?}");
                }
            }
            "place_alone" => {
                let entity = cmd.window_id.and_then(|id| self.entity_for_window_id(id)).filter(|e| !self.is_dialog(*e));
                let at = entity.and_then(|e| match cmd.args[..] {
                    [] => self.home(e).map(|home| home.translation),
                    [x, z] => self.home(e).map(|home| Vector3::new(x, home.translation.y, z)),
                    _ => None,
                });
                let (Some(entity), Some(at)) = (entity, at) else {
                    tracing::warn!("place_alone needs the window_id of an open window and args [] or [x, z]; got {cmd:?}");
                    return;
                };
                let to = self.alone_at(at);
                self.settle_at(entity, to);
                self.show_placed(entity);
            }
            "join_workspaces" => {
                if !matches!(cmd.args[..], [stays, other] if self.join_villages(stays as u32, other as u32)) {
                    tracing::warn!("join_workspaces needs args [stays, other], two workspaces there are; got {cmd:?}");
                }
            }
            "move_workspace" => {
                if !matches!(cmd.args[..], [number, x, z] if self.stand_village_at(number as u32, x, z)) {
                    tracing::warn!("move_workspace needs args [number, x, z] and a workspace there is; got {cmd:?}");
                }
            }
            "delete_workspace" => {
                if !matches!(cmd.args[..], [number] if self.delete_village(number as u32)) {
                    tracing::warn!("delete_workspace needs args [number] of a workspace there is; got {cmd:?}");
                }
            }
            "look_at" | "camera" => {
                let [x, y, z] = cmd.args[..] else {
                    tracing::warn!("look_at needs 3 args [x,y,z]; got {cmd:?}");
                    return;
                };
                self.look_at_point(Vector3::new(x, y, z));
            }
            "land" => match cmd.window_id.and_then(|id| self.entity_for_window_id(id)) {
                Some(entity) => self.go_to_window(entity),
                None => tracing::warn!("land needs the window_id of an open window; got {cmd:?}"),
            },
            "look" => {
                let [right, up] = cmd.args[..] else {
                    tracing::warn!("look needs 2 args [right, up] in degrees; got {cmd:?}");
                    return;
                };
                self.look_by(right.to_radians(), up.to_radians());
            }
            "walk" => {
                let [forward, right] = cmd.args[..] else {
                    tracing::warn!("walk needs 2 args [forward, right]; got {cmd:?}");
                    return;
                };
                self.walk_by(forward, right);
            }
            "reset_view" => self.reset_view(),
            "tray_activate" => {
                let index = cmd.window_id.unwrap_or(0) as usize;
                if !self.tray_activate_index(index) {
                    tracing::warn!(index, "tray_activate for an index with no visible item");
                }
            }
            "output_state" => {
                self.broadcast_event(&SpatilEvent::with_data("output_state", self.outputs.primary().map(|o| o.info.report()).unwrap_or_default()));
            }
            "scene_state" => {
                let event =
                    SpatilEvent::with_data("scene_state", self.scene_report());
                self.broadcast_event(&event);
            }
            "tray_state" => {
                let event = SpatilEvent::with_data("tray_state", self.tray_report());
                self.broadcast_event(&event);
            }
            "menu_state" => {
                let event = SpatilEvent::with_data("menu_state", self.shell.menu_report());
                self.broadcast_event(&event);
            }
            "menu_close" => {
                self.shell.close_menu();
            }
            "text_state" => {
                let event = SpatilEvent::with_data("text_state", self.text_report());
                self.broadcast_event(&event);
            }
            "frame_stats" => {
                let event = SpatilEvent::with_data("frame_stats", self.frame_stats_report());
                self.broadcast_event(&event);
            }
            "level" => {
                if !self.level_command(cmd.text.as_deref().unwrap_or(""), &cmd.args) {
                    tracing::warn!("level needs text: volume|brightness|mic|layout and args [value, muted]; got {cmd:?}");
                }
            }
            "level_state" => {
                let event = SpatilEvent::with_data("level_state", self.shell.level_report());
                self.broadcast_event(&event);
            }
            "keyboard_state" => {
                let event = SpatilEvent::with_data("keyboard_state", self.keyboard_report());
                self.broadcast_event(&event);
            }
            "keyboard_layout" => {
                if !self.keyboard_layout_command(cmd.text.as_deref().unwrap_or("")) {
                    tracing::warn!("keyboard_layout needs text: next|prev; got {cmd:?}");
                }
            }
            "touch" => {
                if !self.touch_command(cmd.text.as_deref().unwrap_or(""), &cmd.args) {
                    tracing::warn!("touch needs text: down|motion|up|cancel and args [slot, x, y]; got {cmd:?}");
                }
            }
            "action" => match spatil_config::keybindings::Action::parse(cmd.text.as_deref().unwrap_or("")) {
                Some(action) => self.run_action(action),
                None => tracing::warn!("action needs text naming a keybinding action; got {cmd:?}"),
            },
            "touch_state" => {
                let event = SpatilEvent::with_data("touch_state", self.touch_report());
                self.broadcast_event(&event);
            }
            "lid" => match cmd.args.first() {
                Some(v) => self.dispatch_lid(*v > 0.5),
                None => tracing::warn!("lid needs args [1] (closed) or [0] (open); got {cmd:?}"),
            },
            "input_devices" => {
                let event = SpatilEvent::with_data("input_devices", self.input_devices_report());
                self.broadcast_event(&event);
            }
            "screenshot" => self.ipc_capture(crate::capture::Kind::Screenshot, cmd.text.as_deref()),
            "bug_bundle" => self.ipc_capture(crate::capture::Kind::BugBundle, cmd.text.as_deref()),
            "stop_sharing" => self.stop_sharing(),
            "frame_stats_reset" => self.reset_frame_stats(),
            "night_light" => self.set_night_light(cmd.args.first().is_some_and(|v| *v > 0.5)),
            "night_light_state" => {
                let event = SpatilEvent::with_data("night_light_state", self.night_light_report());
                self.broadcast_event(&event);
            }
            "session_lock_state" => {
                let event = SpatilEvent::with_data("session_lock_state", self.session_lock_report());
                self.broadcast_event(&event);
            }
            "magnifier_state" => {
                let event = SpatilEvent::with_data("magnifier_state", self.magnifier_report());
                self.broadcast_event(&event);
            }
            "orb_state" => {
                let event = SpatilEvent::with_data("orb_state", self.orb_report());
                self.broadcast_event(&event);
            }
            "agent_phase" => {
                let name = cmd.text.as_deref().unwrap_or("");
                match crate::shell::agent::AgentPhase::parse(name, &cmd.args) {
                    Some(phase) => self.shell.agent.script_phase(phase),
                    None => tracing::warn!("agent_phase needs text: idle|listening|thinking|waiting|working|answering|done; got {cmd:?}"),
                }
            }
            "agent_level" => {
                let level = |i: usize| cmd.args.get(i).copied().unwrap_or(0.0);
                self.shell.agent.set_levels(level(0), level(1));
            }
            "agent_transcript" => self.shell.agent.set_transcript(&agent_text(&cmd.text)),
            "agent_answer" => self.shell.agent.set_answer(&agent_text(&cmd.text)),
            "agent_plan" => {
                let lines: Vec<String> = cmd.lines.iter().map(|l| spatil_services::sanitize::sanitize(l)).collect();
                self.shell.agent.set_plan(&lines);
            },
            "privacy" => self.shell.agent.privacy = cmd.args.first().is_some_and(|v| *v > 0.5),
            "focus_mode" => self.shell.agent.focus = cmd.args.first().is_some_and(|v| *v > 0.5),
            "demo_alert" => self.shell_do(|f| f.demo_alert()),
            "notification" => self.notification_command(cmd.text.as_deref().unwrap_or("")),
            "keep_awake" => match cmd.args.first() {
                Some(v) => self.set_keep_awake(*v > 0.5),
                None => tracing::warn!("keep_awake needs args [1] (on) or [0] (off); got {cmd:?}"),
            },
            "session_state" => {
                let event = SpatilEvent::with_data("session_state", self.session_report());
                self.broadcast_event(&event);
            }
            "output_power" => self.output_power_command(cmd.text.as_deref().unwrap_or("")),
            "outputs" => self.broadcast_event(&SpatilEvent::with_data("outputs", self.outputs_report())),
            "output" => {
                let result = self.output_command(cmd.text.as_deref().unwrap_or(""), &cmd.args);
                if let Err(err) = &result {
                    tracing::warn!("output: {err}");
                }
                let data = serde_json::json!({
                    "applied": result.is_ok(),
                    "error": result.err(),
                    "outputs": self.outputs_report(),
                });
                self.broadcast_event(&SpatilEvent::with_data("output", data));
            }
            "debug_scanout_fence" => match cmd.text.as_deref().map(str::trim) {
                Some("on") => self.debug_scanout_fence(true),
                Some("off") => self.debug_scanout_fence(false),
                _ => tracing::warn!("debug_scanout_fence needs text \"on\" or \"off\"; got {cmd:?}"),
            },
            "debug_screen" => self.debug_screen(cmd.text.as_deref().unwrap_or("none")),
            "debug_background" => match cmd.text.as_deref().map(str::trim) {
                Some("on") => self.debug_background(true),
                Some("off") => self.debug_background(false),
                _ => tracing::warn!("debug_background needs text \"on\" or \"off\"; got {cmd:?}"),
            },
            "debug_output_add" => self.debug_output_add(cmd.text.as_deref().unwrap_or("")),
            "debug_output_remove" => self.debug_output_remove(cmd.text.as_deref().unwrap_or("").trim()),
            "debug_output_resize" => self.debug_output_resize(cmd.text.as_deref().unwrap_or("")),
            "debug_key" => match (cmd.text.as_deref().map(str::trim), &cmd.args[..]) {
                _ if self.backend.native() => tracing::warn!("debug_key is nested only"),
                (Some(way @ ("down" | "up")), [code]) => self.debug_key(*code as u32, way == "down"),
                _ => tracing::warn!("debug_key needs text down or up and args [code]; got {cmd:?}"),
            },
            "debug_samples" => match self.backend.native() {
                true => tracing::warn!("debug_samples is nested only"),
                false => self.shell_do(|f| f.use_samples()),
            },
            "debug_drawer" => match self.backend.native() {
                true => tracing::warn!("debug_drawer is nested only"),
                false => self.broadcast_event(&SpatilEvent::with_data("debug_drawer", self.drawer_contents())),
            },
            "debug_picture" => {
                let mut words = cmd.text.as_deref().unwrap_or("").split_whitespace();
                let path = words.next().unwrap_or("").to_string();
                if let Err(err) = self.debug_picture(&path, words.next()) {
                    tracing::warn!("debug_picture: {err}");
                }
            }
            "debug_password" => match self.backend.native() {
                true => tracing::warn!("debug_password is nested only"),
                false => self.broadcast_event(&SpatilEvent::with_data("debug_password", self.password_contents())),
            },
            "debug_pointer" => match cmd.args[..] {
                [x, y] if !self.backend.native() && cmd.text.as_deref().map(str::trim) == Some("wheel") => {
                    self.handle_pointer_axis(winit::event::MouseScrollDelta::LineDelta(-x, y), false)
                }
                [x, y] if !self.backend.native() && cmd.text.as_deref() == Some("fingers") => {
                    let pixels = winit::dpi::PhysicalPosition::new(-x as f64, y as f64);
                    self.handle_pointer_axis(winit::event::MouseScrollDelta::PixelDelta(pixels), (x, y) == (0.0, 0.0))
                }
                [dx, dy] if !self.backend.native() && cmd.text.as_deref() == Some("by") => {
                    self.dispatch_pointer_motion_relative((dx as f64, dy as f64).into(), (dx as f64, dy as f64).into(), 0)
                }
                [x, y] if !self.backend.native() => {
                    // Moved here, so it is here, wherever the host's own pointer is.
                    self.cursor.inside = true;
                    self.dispatch_constrained_motion(self.pointed_through((x as f64, y as f64).into()))
                }
                [_, _] => tracing::warn!("debug_pointer is nested only"),
                _ => tracing::warn!("debug_pointer needs args [x, y]; got {cmd:?}"),
            },
            "debug_gesture" => {
                if self.backend.native() {
                    tracing::warn!("debug_gesture is nested only");
                } else if !self.gesture_command(cmd.text.as_deref().unwrap_or(""), &cmd.args) {
                    tracing::warn!("debug_gesture needs text: swipe|pinch begin [fingers], swipe by [dx, dy], pinch to [scale], or swipe|pinch end; got {cmd:?}");
                }
            }
            "idle_status" => {
                let event = SpatilEvent::with_data("idle_status", self.idle_report());
                self.broadcast_event(&event);
            }
            "x11_state" => {
                let event = SpatilEvent::with_data("x11_state", self.x11_report());
                self.broadcast_event(&event);
            }
            "child_env" => {
                let event = SpatilEvent::with_data("child_env", crate::shell::launch::child_env_report());
                self.broadcast_event(&event);
            }
            "session" => match cmd.text.as_deref().and_then(crate::shell::session::SessionCommand::parse) {
                Some(command) => self.session_command(command),
                None => tracing::warn!("session needs text: lock|sleep|logout|restart|shutdown; got {cmd:?}"),
            },
            "alerts" => {
                self.shell.agent.alerts = cmd.args.first().map_or(0, |v| v.max(0.0).round() as u32);
            }
            "show" | "map" => match cmd.window_id {
                Some(window_id) if self.reveal_window(window_id) => {}
                Some(window_id) => tracing::warn!(window_id, "show for unknown window_id"),
                None => tracing::warn!("show command needs a window_id"),
            },
            "close" => match cmd.window_id {
                Some(window_id) if self.close_window_by_id(window_id) => {}
                Some(window_id) => tracing::warn!(window_id, "close for unknown window_id"),
                None => tracing::warn!("close command needs a window_id"),
            },
            other => tracing::warn!("ignoring unknown IPC command: {other:?}{}", spatil_ipc::msg::renamed(other).unwrap_or("")),
        }
    }

    /// Puts a window in the free place nearest a point and reveals it (ends map-postponement).
    fn set_window_transform(&mut self, window_id: u32, translation: Vector3<f32>) -> bool {
        let Some(entity) = self.entity_for_window_id(window_id) else {
            return false;
        };
        if self.is_dialog(entity) {
            return true;
        }
        self.settle_near(entity, translation);
        self.show_placed(entity);
        true
    }

    /// A script gave it a place: it goes there, and you stay where you are.
    fn show_placed(&mut self, entity: Entity) {
        self.go_home(entity, self.config.animation.open_ms);
        let _ = self.world.remove_one::<crate::scene::components::Unplaced>(entity);
        if let Ok(surface) = self.world.query_one_mut::<&mut WaylandSurface>(entity) {
            surface.visible = true;
        }
    }

    fn reveal_window(&mut self, window_id: u32) -> bool {
        let Some(entity) = self.entity_for_window_id(window_id) else {
            return false;
        };
        if self.world.get::<&WaylandSurface>(entity).is_ok_and(|surface| surface.committed_at.is_some()) {
            self.land_opened(entity);
        }
        if let Ok(surface) = self.world.query_one_mut::<&mut WaylandSurface>(entity) {
            surface.visible = true;
        }
        true
    }

    fn close_window_by_id(&mut self, window_id: u32) -> bool {
        let Some(surface_id) = self.surface_id_for_window(window_id) else {
            return false;
        };
        match self.toplevels.iter().find(|t| t.wl_surface().id() == surface_id).cloned() {
            Some(toplevel) => {
                self.ask_to_close(&toplevel);
                true
            }
            None => false,
        }
    }

    fn surface_id_for_window(&self, window_id: u32) -> Option<ObjectId> {
        self.world
            .query::<&WaylandSurface>()
            .iter()
            .find(|(_, s)| s.window_id == window_id)
            .map(|(_, s)| s.id.clone())
    }
}

#[cfg(test)]
#[path = "../tests/ipc/commands.rs"]
mod tests;
