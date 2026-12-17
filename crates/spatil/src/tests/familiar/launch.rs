use super::*;

fn shell() -> Shell {
    Shell::default()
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
