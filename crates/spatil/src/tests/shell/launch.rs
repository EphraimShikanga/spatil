use super::*;

fn shell() -> ShellConfig {
    ShellConfig::default()
}

#[test]
fn a_configured_command_beats_every_default() {
    let mut config = shell();
    config.commands.network = "my-own-tool --flag".to_string();
    assert_eq!(
        resolve(&ModuleId::Network, &config).as_deref(),
        Some("my-own-tool --flag"),
        "a configured command is used even when it is not on PATH",
    );
}

#[test]
fn blank_configuration_falls_back_to_the_defaults() {
    let mut config = shell();
    config.commands.network = "   ".to_string();
    let resolved = resolve(&ModuleId::Network, &config);
    assert!(
        resolved.is_none() || resolved.as_deref() == Some("nm-connection-editor"),
        "got {resolved:?}",
    );
}

#[test]
fn a_tray_item_never_resolves_to_a_control_application() {
    assert!(resolve(&ModuleId::Tray("x".to_string()), &shell()).is_none());
}

#[test]
fn path_lookup_finds_a_real_binary_and_rejects_nonsense() {
    assert!(on_path("sh"), "sh must be on PATH in any sane environment");
    assert!(!on_path("definitely-not-a-real-binary-xyz"));
    assert!(!on_path("/nonexistent/path/to/tool"));
}

#[test]
fn the_missing_message_names_something_installable() {
    let message = describe_missing(&ModuleId::Bluetooth);
    assert!(message.contains("blueman-manager"), "{message}");
    assert!(message.contains("shell.commands"), "{message}");
}

fn env(overrides: &[(&str, &str)]) -> ChildEnv {
    ChildEnv {
        socket: Some("spatil-0".into()),
        ipc: Some("spatil-0".into()),
        display: None,
        cursor: Some(("Bibata".into(), 24)),
        overrides: overrides.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
    }
}

fn value<'a>(list: &'a [(String, Option<String>)], key: &str) -> Option<&'a Option<String>> {
    list.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

#[test]
fn without_an_x_display_children_get_the_session_and_only_wayland() {
    let list = resolved(&env(&[]));
    let names: Vec<&str> = list.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        names,
        [
            "WAYLAND_DISPLAY",
            "SPATIL_SOCKET",
            "XDG_CURRENT_DESKTOP",
            "XDG_SESSION_TYPE",
            "DISPLAY",
            "NOTIFY_SOCKET",
            "ELECTRON_OZONE_PLATFORM_HINT",
            "QT_QPA_PLATFORM",
            "SDL_VIDEODRIVER",
            "MOZ_ENABLE_WAYLAND",
            "XCURSOR_THEME",
            "XCURSOR_SIZE",
        ]
    );
    assert_eq!(value(&list, "WAYLAND_DISPLAY"), Some(&Some("spatil-0".into())));
    assert_eq!(value(&list, "XDG_CURRENT_DESKTOP"), Some(&Some("spatil".into())));
    assert_eq!(value(&list, "XDG_SESSION_TYPE"), Some(&Some("wayland".into())));
    assert_eq!(value(&list, "DISPLAY"), Some(&None), "DISPLAY is removed");
    assert_eq!(value(&list, "NOTIFY_SOCKET"), Some(&None));
    assert_eq!(value(&list, "XCURSOR_SIZE"), Some(&Some("24".into())));
}

#[test]
fn with_an_x_display_apps_that_have_nothing_else_may_use_it() {
    let list = resolved(&ChildEnv { display: Some(":3".into()), ..env(&[]) });
    assert_eq!(value(&list, "DISPLAY"), Some(&Some(":3".into())));
    assert_eq!(value(&list, "QT_QPA_PLATFORM"), Some(&Some("wayland;xcb".into())), "Wayland first");
    assert_eq!(value(&list, "SDL_VIDEODRIVER"), Some(&Some("wayland,x11".into())), "Wayland first");
    assert_eq!(value(&list, "_JAVA_AWT_WM_NONREPARENTING"), Some(&Some("1".into())));
}

#[test]
fn before_the_socket_exists_there_is_no_wayland_display_to_give() {
    let list = resolved(&ChildEnv::default());
    assert_eq!(value(&list, "WAYLAND_DISPLAY"), None);
    assert_eq!(value(&list, "XCURSOR_THEME"), None);
    assert_eq!(value(&list, "XDG_CURRENT_DESKTOP"), Some(&Some("spatil".into())));
}

#[test]
fn child_env_is_merged_last_a_string_sets_and_an_empty_one_removes() {
    let list = resolved(&env(&[("QT_QPA_PLATFORM", "wayland;xcb"), ("SDL_VIDEODRIVER", ""), ("EDITOR", "hx"), ("DISPLAY", ":7")]));
    assert_eq!(value(&list, "QT_QPA_PLATFORM"), Some(&Some("wayland;xcb".into())), "overrides a built-in");
    assert_eq!(value(&list, "SDL_VIDEODRIVER"), Some(&None), "an empty string removes a built-in");
    assert_eq!(value(&list, "EDITOR"), Some(&Some("hx".into())), "adds a new one");
    assert_eq!(value(&list, "DISPLAY"), Some(&Some(":7".into())), "even DISPLAY, if asked for");
    assert_eq!(list.iter().filter(|(k, _)| k == "QT_QPA_PLATFORM").count(), 1);
}

#[test]
fn applying_the_environment_follows_the_merge_order() {
    let list = child_env(&env(&[("XDG_CURRENT_DESKTOP", "spatil:wlroots")]));
    let last = list.iter().rev().find(|(k, _)| k == "XDG_CURRENT_DESKTOP").unwrap();
    assert_eq!(last.1.as_deref(), Some("spatil:wlroots"), "the override comes after the built-in, so it wins");
}

#[test]
fn a_program_that_is_not_there_is_an_error() {
    let mut cmd = Command::new("/nowhere/at/all");
    apply_child_env(&mut cmd);
    assert_eq!(start(&mut cmd).unwrap_err().kind(), std::io::ErrorKind::NotFound);
}
