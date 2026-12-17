use super::*;

#[test]
fn ipc_names_map_to_the_panel_commands() {
    assert_eq!(SessionCommand::parse("lock"), Some(SessionCommand::Lock));
    assert_eq!(SessionCommand::parse("logout").and_then(SessionCommand::action), Some(Action::TerminateSession));
    assert_eq!(SessionCommand::parse("restart").and_then(SessionCommand::action), Some(Action::Reboot));
    assert_eq!(SessionCommand::parse("shutdown").and_then(SessionCommand::action), Some(Action::PowerOff));
    assert_eq!(SessionCommand::parse("sleep").and_then(SessionCommand::action), Some(Action::Suspend));
    assert_eq!(SessionCommand::Lock.action(), None, "Lock runs lock_command, never LockSession");
    assert_eq!(SessionCommand::parse("reboot"), None);
}

#[test]
fn lock_always_works_and_the_rest_follow_can() {
    let g = Gates { sleep: false, log_out: true, restart: true, shut_down: false };
    assert!(gated(Some(&g), SessionCommand::Lock));
    assert!(!gated(Some(&g), SessionCommand::Sleep));
    assert!(gated(Some(&g), SessionCommand::Row(SessionAction::LogOut)));
    assert!(!gated(Some(&g), SessionCommand::Row(SessionAction::ShutDown)));
    assert!(gated(None, SessionCommand::Lock), "no logind: Lock still works");
    assert!(!gated(None, SessionCommand::Row(SessionAction::Restart)));
}
