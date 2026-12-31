use super::*;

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
