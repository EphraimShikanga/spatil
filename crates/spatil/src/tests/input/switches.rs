use super::*;
use spatil_config::keybindings::Adjust;

#[test]
fn locked_lid_actions_leave_the_world_alone() {
    assert!(lid_action_allowed(&Action::Lock, true));
    assert!(lid_action_allowed(&Action::Exec("x".into()), true));
    assert!(lid_action_allowed(&Action::Brightness(Adjust::Increase), true));
    assert!(!lid_action_allowed(&Action::ResetView, true));
    assert!(lid_action_allowed(&Action::ResetView, false));
    assert!(!lid_action_allowed(&Action::Familiar, false));
    assert!(!lid_action_allowed(&Action::FocusNext, false));
}
