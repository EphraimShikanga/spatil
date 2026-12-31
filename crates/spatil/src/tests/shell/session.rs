use super::*;

#[test]
fn ipc_names_map_to_the_panel_commands() {
    assert_eq!(SessionCommand::parse("lock"), Some(SessionCommand::Lock));
    assert_eq!(SessionCommand::parse("logout").and_then(action), Some(Action::TerminateSession));
    assert_eq!(SessionCommand::parse("restart").and_then(action), Some(Action::Reboot));
    assert_eq!(SessionCommand::parse("shutdown").and_then(action), Some(Action::PowerOff));
    assert_eq!(SessionCommand::parse("sleep").and_then(action), Some(Action::Suspend));
    assert_eq!(action(SessionCommand::Lock), None, "Lock runs lock_command, never LockSession");
    assert_eq!(SessionCommand::parse("reboot"), None);
}
