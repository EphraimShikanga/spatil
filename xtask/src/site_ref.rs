//! `site-ref`: the website's generated reference, from the starter config and spatil-config.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};
use spatil_config::{Action, KeyCombo, SpatilConfig};

use crate::config_doc::{self, Block, Doc};

pub fn run(check: bool) -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let files = match generate() {
        Ok(files) => files,
        Err(err) => {
            eprintln!("site-ref: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut stale = Vec::new();
    for (path, text) in files {
        let path: PathBuf = root.join(path);
        let current = std::fs::read_to_string(&path).unwrap_or_default();
        if current == text {
            continue;
        }
        if check {
            stale.push(path.display().to_string());
        } else if let Err(err) = std::fs::create_dir_all(path.parent().unwrap())
            .and_then(|()| std::fs::write(&path, text))
        {
            eprintln!("site-ref: {}: {err}", path.display());
            return ExitCode::FAILURE;
        } else {
            println!("wrote {}", path.display());
        }
    }
    if stale.is_empty() {
        if check {
            println!("site reference is up to date");
        }
        ExitCode::SUCCESS
    } else {
        eprintln!("site reference is out of date; run `cargo xtask site-ref`:");
        for path in stale {
            eprintln!("  {path}");
        }
        ExitCode::FAILURE
    }
}

pub fn generate() -> Result<Vec<(&'static str, String)>, String> {
    let source = spatil_config::EXAMPLE_CONFIG;
    toml::from_str::<SpatilConfig>(source).map_err(|err| format!("assets/spatil.toml: {err}"))?;
    let doc = config_doc::parse(source)?;
    validate_optional_keys(&doc)?;
    Ok(vec![
        ("site/src/data/ref/config.json", pretty(&config_json(&doc))),
        ("site/src/data/ref/keybindings.json", pretty(&keybindings_json(&doc)?)),
        ("site/src/data/ref/ipc.json", pretty(&ipc_json())),
        ("site/src/data/ref/protocols.json", pretty(&protocols_json(&compositor_sources()?)?)),
    ])
}

fn pretty(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap();
    text.push('\n');
    text
}

fn blocks_json(blocks: &[Block]) -> Value {
    Value::Array(
        blocks
            .iter()
            .map(|b| match b {
                Block::Para(text) => json!({ "kind": "p", "text": text }),
                Block::Pre(text) => json!({ "kind": "pre", "text": text }),
            })
            .collect(),
    )
}

pub fn config_json(doc: &Doc) -> Value {
    let sections: Vec<Value> = doc
        .sections
        .iter()
        .filter(|s| !(s.name.is_empty() && s.keys.is_empty()))
        .map(|s| {
            let keys: Vec<Value> = s
                .keys
                .iter()
                .map(|k| {
                    json!({
                        "name": k.name,
                        "value": k.value,
                        "type": k.kind,
                        "optional": k.optional,
                        "summary": k.summary,
                        "description": blocks_json(&k.description),
                    })
                })
                .collect();
            let description = if s.name == "keybindings" {
                blocks_json(&s.description[..1.min(s.description.len())])
            } else {
                blocks_json(&s.description)
            };
            json!({
                "name": s.name,
                "array": s.array,
                "commented": s.commented,
                "description": description,
                "keys": keys,
            })
        })
        .collect();
    json!({
        "source": "assets/spatil.toml",
        "intro": blocks_json(&doc.intro),
        "sections": sections,
    })
}

/// The socket's commands, by group, and the events Spatil sends unasked.
pub fn ipc_json() -> Value {
    use spatil_ipc::catalogue::{COMMANDS, EVENTS, GROUPS};
    let fields = |s: &str| (!s.is_empty()).then(|| s.to_string());
    let groups: Vec<Value> = GROUPS
        .iter()
        .map(|g| {
            let commands: Vec<Value> = COMMANDS
                .iter()
                .filter(|c| c.group == *g)
                .map(|c| {
                    json!({
                        "name": c.name,
                        "aliases": c.aliases,
                        "summary": c.summary,
                        "window": fields(c.window),
                        "args": fields(c.args),
                        "text": fields(c.text),
                        "lines": fields(c.lines),
                        "reply": c.reply,
                        "example": format!("spatil msg {}", c.example),
                        "json": serde_json::to_value(spatil_ipc::msg::parse_line(c.example).expect("catalogue examples parse")).unwrap(),
                    })
                })
                .collect();
            json!({ "name": g, "commands": commands })
        })
        .collect();
    let events: Vec<Value> = EVENTS.iter().map(|e| json!({ "name": e.name, "summary": e.summary, "carries": e.carries })).collect();
    json!({ "source": "crates/spatil-ipc/src/catalogue.rs", "groups": groups, "events": events })
}

/// The Wayland globals each of Smithay's protocol states advertises, and what they let apps do.
/// A state Spatil creates that is missing here fails `site-ref`, so the list can't fall behind.
const PROTOCOLS: &[(&str, &[&str], &str, &str)] = &[
    ("CompositorState", &["wl_compositor", "wl_subcompositor"], "Core", "Surfaces and subsurfaces: what every app draws into."),
    ("ShmState", &["wl_shm"], "Core", "Buffers in shared memory, for apps that draw on the CPU."),
    ("DmabufState", &["zwp_linux_dmabuf_v1"], "Core", "GPU buffers handed over without a copy."),
    ("SeatState", &["wl_seat"], "Core", "The keyboard, pointer and touch."),
    ("OutputManagerState", &["wl_output", "zxdg_output_manager_v1"], "Core", "The displays, their modes, scale and names."),
    ("DataDeviceState", &["wl_data_device_manager"], "Clipboard", "Copy, paste, and drag and drop."),
    ("PrimarySelectionState", &["zwp_primary_selection_device_manager_v1"], "Clipboard", "Middle-click paste."),
    ("XdgShellState", &["xdg_wm_base"], "Windows", "Application windows and their popups."),
    ("XdgDecorationState", &["zxdg_decoration_manager_v1"], "Windows", "Who draws a window's title bar: the app or Spatil."),
    ("XdgDialogState", &["xdg_wm_dialog_v1"], "Windows", "Dialogs that stay with their window."),
    ("XdgActivationState", &["xdg_activation_v1"], "Windows", "One app handing focus to another, as a link opening in a browser does."),
    ("XdgForeignState", &["zxdg_exporter_v2", "zxdg_importer_v2"], "Windows", "A dialog from one process belonging to another's window, as portals need."),
    ("ForeignToplevelListState", &["ext_foreign_toplevel_list_v1"], "Windows", "A list of open windows, for docks and switchers."),
    ("WlrLayerShellState", &["zwlr_layer_shell_v1"], "Shells", "Bars, launchers, notifications and wallpapers."),
    ("SessionLockManagerState", &["ext_session_lock_manager_v1"], "Shells", "Lock screens such as hyprlock and swaylock."),
    ("IdleNotifierState", &["ext_idle_notifier_v1"], "Shells", "Telling idle daemons such as swayidle and hypridle when you step away and come back."),
    ("IdleInhibitManagerState", &["zwp_idle_inhibit_manager_v1"], "Drawing", "A video you can see keeps the screen on; one you can't see doesn't."),
    ("OutputPowerManagerState", &["zwlr_output_power_manager_v1"], "Shells", "Letting idle daemons such as swayidle turn the screen off and on. Refused while locked, except to turn it on."),
    ("OutputManagementState", &["zwlr_output_manager_v1"], "Shells", "Display tools such as wlr-randr, kanshi and wdisplays listing the monitors and changing their mode, place, rotation, scale and on/off, all at once or not at all."),
    ("SecurityContextState", &["wp_security_context_manager_v1"], "Shells", "A sandbox such as Flatpak marking its apps, which then can't see the screen, the other windows or the screen settings."),
    ("ExtImageCopyCaptureManagerV1", &["ext_image_copy_capture_manager_v1"], "Screen", "Apps taking pictures of a screen or a window, for screenshots, recording and sharing. Not for sandboxed apps."),
    ("ExtOutputImageCaptureSourceManagerV1", &["ext_output_image_capture_source_manager_v1"], "Screen", "A screen to take pictures of."),
    ("ExtForeignToplevelImageCaptureSourceManagerV1", &["ext_foreign_toplevel_image_capture_source_manager_v1"], "Screen", "A single window to take pictures of: flat and whole, wherever it stands."),
    ("ZwlrScreencopyManagerV1", &["zwlr_screencopy_manager_v1"], "Screen", "The older way to take pictures of a screen, for tools such as grim and wf-recorder. Not for sandboxed apps."),
    ("ViewporterState", &["wp_viewporter"], "Drawing", "Scaling and cropping a buffer, as video players do."),
    ("FractionalScaleManagerState", &["wp_fractional_scale_manager_v1"], "Drawing", "Apps drawing sharp at 125%, 150% and other fractional scales, told the scale of the screen they are on."),
    ("SinglePixelBufferState", &["wp_single_pixel_buffer_manager_v1"], "Drawing", "Plain colour surfaces without a buffer to fill."),
    ("PresentationState", &["wp_presentation"], "Drawing", "When a frame reached the screen, for smooth video and games."),
    ("CursorShapeManagerState", &["wp_cursor_shape_manager_v1"], "Input", "Apps name a cursor and Spatil draws it from your theme."),
    ("PointerConstraintsState", &["zwp_pointer_constraints_v1"], "Input", "Locking or confining the pointer, for games and remote desktops."),
    ("RelativePointerManagerState", &["zwp_relative_pointer_manager_v1"], "Input", "Raw pointer motion, for games."),
    ("PointerGesturesState", &["zwp_pointer_gestures_v1"], "Input", "Touchpad pinches and swipes, for apps that zoom or swipe."),
    ("KeyboardShortcutsInhibitState", &["zwp_keyboard_shortcuts_inhibit_manager_v1"], "Input", "Virtual machines and remote desktops taking every key."),
    ("TextInputManagerState", &["zwp_text_input_manager_v3"], "Input", "Text fields talking to an input method."),
    ("InputMethodManagerState", &["zwp_input_method_manager_v2"], "Input", "Input methods such as fcitx5, for other scripts and languages."),
    ("VirtualKeyboardManagerState", &["zwp_virtual_keyboard_manager_v1"], "Input", "On-screen keyboards and input methods typing keys."),
];

/// States in the source that are not protocols, and globals listed under their state's name.
const NOT_PROTOCOLS: &[&str] = &["ModuleState", "SpatilState", "WgpuState", "ZwlrOutputPowerManagerV1", "ZwlrOutputManagerV1"];

fn compositor_sources() -> Result<Vec<String>, String> {
    fn walk(dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
        for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "tests") {
                    walk(&path, out)?;
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/spatil/src"), &mut out)?;
    Ok(out)
}

/// Every `SomethingState::new…` in the compositor's source, as its name, and every global Spatil makes itself.
fn states_created(sources: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for source in sources {
        for (at, _) in source.match_indices("State::new") {
            let start = source[..at].rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_').map_or(0, |i| i + 1);
            let name = format!("{}State", &source[start..at]);
            if !out.contains(&name) {
                out.push(name);
            }
        }
        for made in source.split("create_global::<SpatilState, ").skip(1) {
            let name = made.split([',', '>']).next().unwrap_or_default().trim().to_string();
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

pub fn protocols_json(sources: &[String]) -> Result<Value, String> {
    let created = states_created(sources);
    let unknown: Vec<&String> = created.iter().filter(|s| !NOT_PROTOCOLS.contains(&s.as_str()) && !PROTOCOLS.iter().any(|p| p.0 == *s)).collect();
    if !unknown.is_empty() {
        return Err(format!("Spatil creates {unknown:?}; add what they advertise to PROTOCOLS in xtask/src/site_ref.rs"));
    }
    let shown: Vec<Value> = PROTOCOLS
        .iter()
        .filter(|p| created.iter().any(|c| c == p.0))
        .map(|(_, globals, group, does)| json!({ "globals": globals, "group": group, "does": does }))
        .collect();
    Ok(json!({ "source": "crates/spatil/src", "protocols": shown }))
}

/// Every commented-out key, written in, must still be a valid config.
fn validate_optional_keys(doc: &Doc) -> Result<(), String> {
    for section in &doc.sections {
        for key in section.keys.iter().filter(|k| k.optional && !section.name.is_empty()) {
            let open = if section.array { format!("[[{}]]", section.name) } else { format!("[{}]", section.name) };
            let text = format!("{open}\n{} = {}\n", key.name, key.value);
            toml::from_str::<SpatilConfig>(&text)
                .map_err(|err| format!("[{}] {} = {}: {err}", section.name, key.name, key.value))?;
        }
    }
    Ok(())
}

pub struct ActionDoc {
    pub names: Vec<String>,
    pub description: String,
}

/// The "Actions:" list in the comment above `[keybindings]`, and the prose around it.
pub fn actions(raw: &[String]) -> Result<(Vec<Block>, Vec<ActionDoc>, Vec<Block>), String> {
    let start = raw
        .iter()
        .position(|l| l.trim() == "Actions:")
        .ok_or("no \"Actions:\" line above [keybindings]")?;
    let syntax = config_doc::blocks(&raw[..start]);
    let mut list: Vec<ActionDoc> = Vec::new();
    let mut end = raw.len();
    for (i, line) in raw.iter().enumerate().skip(start + 1) {
        let trimmed = line.trim();
        let indent = line.len() - line.trim_start().len();
        if trimmed.starts_with('"') {
            let (names, description) = trimmed
                .split_once(" — ")
                .ok_or_else(|| format!("action line without \" — \": {trimmed}"))?;
            let names = names
                .split(" / ")
                .map(|n| n.trim().trim_matches('"').to_string())
                .collect();
            list.push(ActionDoc { names, description: description.trim().to_string() });
        } else if indent > 4 && !list.is_empty() {
            let last = list.last_mut().unwrap();
            last.description.push(' ');
            last.description.push_str(trimmed);
        } else {
            end = i;
            break;
        }
    }
    let notes: Vec<String> = raw[end..].iter().map(|l| l.trim_start().to_string()).collect();
    Ok((syntax, list, config_doc::blocks(&notes)))
}

/// `focus <left|right>` becomes `focus left` and `focus right`; `exec <command>` becomes `exec x`,
/// `workspace <number>` becomes `workspace 1`.
pub fn expand(name: &str) -> Vec<String> {
    let (Some(open), Some(close)) = (name.find('<'), name.find('>')) else {
        return vec![name.to_string()];
    };
    let inner = &name[open + 1..close];
    let options: Vec<&str> = if inner.contains('|') { inner.split('|').collect() } else { vec![if inner == "number" { "1" } else { "x" }] };
    options
        .into_iter()
        .flat_map(|o| expand(&format!("{}{}{}", &name[..open], o, &name[close + 1..])))
        .collect()
}

pub fn keybindings_json(doc: &Doc) -> Result<Value, String> {
    let section = doc
        .sections
        .iter()
        .find(|s| s.name == "keybindings")
        .ok_or("no [keybindings] in assets/spatil.toml")?;
    let (syntax, list, notes) = actions(&section.raw)?;
    for action in &list {
        for name in action.names.iter().flat_map(|n| expand(n)) {
            if Action::parse(&name).is_none() {
                return Err(format!("the action list names {name:?}, which Action::parse rejects"));
            }
        }
    }
    let named: Vec<String> = list.iter().flat_map(|a| a.names.iter().flat_map(|n| expand(n))).collect();
    let free: Vec<&str> = list
        .iter()
        .flat_map(|a| &a.names)
        .filter(|n| n.contains('<') && !n.contains('|'))
        .map(|n| &n[..n.find('<').unwrap()])
        .collect();
    let builtin = SpatilConfig::default().keybindings;
    let mut bindings = Vec::new();
    for b in &section.bindings {
        if KeyCombo::parse(&b.combo).is_none() {
            return Err(format!("[keybindings] {:?}: not a key combo", b.combo));
        }
        if Action::parse(&b.action).is_none() {
            return Err(format!("[keybindings] {:?} = {:?}: not an action", b.combo, b.action));
        }
        if !named.contains(&b.action) && !free.iter().any(|p| b.action.starts_with(p)) {
            return Err(format!("[keybindings] {:?} = {:?}: the action list above it does not describe this action", b.combo, b.action));
        }
        bindings.push(json!({
            "combo": b.combo,
            "action": b.action,
            "note": b.note,
            "commented": b.commented,
            "builtin": builtin.get(&b.combo) == Some(&b.action),
            "lead": blocks_json(&b.lead),
        }));
    }
    let in_file: std::collections::HashSet<&str> =
        section.bindings.iter().filter(|b| !b.commented).map(|b| b.combo.as_str()).collect();
    let mut builtin_only: Vec<Value> = builtin
        .iter()
        .filter(|(combo, _)| !in_file.contains(combo.as_str()))
        .map(|(combo, action)| json!({ "combo": combo, "action": action }))
        .collect();
    builtin_only.sort_by(|a, b| a["combo"].as_str().cmp(&b["combo"].as_str()));
    let actions: Vec<Value> = list
        .iter()
        .map(|a| json!({ "names": a.names, "description": a.description }))
        .collect();
    Ok(json!({
        "source": "assets/spatil.toml",
        "syntax": blocks_json(&syntax),
        "actions": actions,
        "notes": blocks_json(&notes),
        "bindings": bindings,
        "builtin_only": builtin_only,
    }))
}

#[cfg(test)]
#[path = "tests/site_ref.rs"]
mod tests;
