use super::*;

#[test]
fn shift_tab_matches_a_shift_tab_binding() {
    let combo = KeyCombo::parse("Alt+Shift+Tab").unwrap();
    let mods = ModifiersState { alt: true, shift: true, ..Default::default() };
    assert_eq!(key_combo(&mods, Keysym::from(keysyms::KEY_ISO_Left_Tab)), combo);
}

#[test]
fn only_the_ways_out_survive_a_client_taking_the_keys() {
    for switching in [false, true] {
        assert!(matches!(reserved_action(Some(&Action::Lock), None, switching), Some(Action::Lock)));
        assert!(matches!(reserved_action(None, Some(3), switching), Some(Action::ChangeVt(3))));
        assert!(reserved_action(Some(&Action::ToggleGroup), None, switching).is_none());
        assert!(reserved_action(Some(&Action::CloseWindow), None, switching).is_none());
        assert!(reserved_action(None, None, switching).is_none());
    }
    assert!(reserved_action(Some(&Action::FocusNext), None, false).is_none(), "an inhibiting client gets Alt+Tab");
    assert!(matches!(reserved_action(Some(&Action::FocusPrev), None, true), Some(Action::FocusPrev)));
}

#[test]
fn vt_keysyms_map_to_terminals() {
    assert_eq!(vt_switch_target(Keysym::new(keysyms::KEY_XF86Switch_VT_1)), Some(1));
    assert_eq!(vt_switch_target(Keysym::new(keysyms::KEY_XF86Switch_VT_12)), Some(12));
    // Plain F1 is not a VT switch: the keymap only yields XF86Switch_VT_n with Ctrl+Alt.
    assert_eq!(vt_switch_target(Keysym::new(keysyms::KEY_F1)), None);
    assert_eq!(vt_switch_target(Keysym::new(keysyms::KEY_a)), None);
}

#[test]
fn an_app_hears_a_key_come_up_only_if_it_heard_it_go_down() {
    let mut keys = KeptKeys::default();
    keys.pressed(38, true);
    keys.pressed(56, false);
    assert!(!keys.released(56));
    assert!(keys.released(38));
    assert!(!keys.released(38), "once");
}

#[test]
fn a_key_whose_release_was_lost_is_not_kept_the_next_time() {
    let mut keys = KeptKeys::default();
    keys.pressed(38, true);
    keys.pressed(38, false);
    assert!(!keys.released(38));
}
