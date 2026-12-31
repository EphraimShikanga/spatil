use super::*;

#[test]
fn bluetooth_devices_move_between_groups() {
    let mut demo = Demo::design();
    demo.bluetooth_action(1);
    assert_eq!(demo.bluetooth[1].state, BtState::Paired, "Disconnect moves to Paired");
    assert_eq!(demo.bluetooth[1].detail(), "Not connected");
    demo.bluetooth_action(1);
    assert_eq!(demo.bluetooth[1].state, BtState::Connected, "Connect moves back");
    assert_eq!(demo.bluetooth[1].detail(), "Battery 45%");
    demo.bluetooth_action(3);
    assert_eq!(demo.bluetooth[3].state, BtState::Paired, "Pair moves to Paired");
    assert_eq!(demo.devices(BtState::Nearby).len(), 0);
}

#[test]
fn clear_all_and_actions_remove_cards() {
    let mut demo = Demo::design();
    demo.alert_action(0, 1);
    assert_eq!(demo.alerts.len(), 2);
    assert_eq!(demo.alerts[0].title, "Wanjiru");
    demo.clear_alerts();
    assert!(demo.alerts.is_empty());
    assert_eq!(demo.earlier.len(), 2, "Earlier stays");
}

#[test]
fn a_stack_expands_into_its_cards() {
    let mut demo = Demo::design();
    demo.expand_stack(2);
    assert_eq!(demo.alerts.len(), 5);
    assert!(demo.alerts[2].stacked.is_empty());
    assert_eq!(demo.alerts[2].body, "", "the 'and 2 more' line goes");
    assert_eq!((demo.alerts[3].app.as_str(), demo.alerts[3].when.as_str()), ("Downloads", "12 min"));
}

#[test]
fn stopping_every_privacy_row_turns_privacy_off() {
    let mut demo = Demo::design();
    assert!(!demo.stop_privacy(0));
    assert_eq!(demo.privacy[0].app, "Firefox");
    assert!(demo.stop_privacy(0));
}

#[test]
fn session_rows_open_cancel_and_confirm() {
    let mut demo = Demo::design();
    assert_eq!(demo.confirm, Some(SessionAction::ShutDown), "the design shows Shut down open");
    demo.confirm = Some(SessionAction::Restart);
    assert_eq!(demo.session_confirm(), Some(SessionAction::Restart));
    assert_eq!(demo.confirm, None, "confirming closes it");
    assert_eq!(demo.session_confirm(), None);
}

#[test]
fn power_mode_lines_follow_the_prompt() {
    assert_eq!(PowerMode::Saver.line(), "Longest battery, slower when busy.");
    assert_eq!(PowerMode::Performance.line(), "Full speed all the time, uses more power.");
}
