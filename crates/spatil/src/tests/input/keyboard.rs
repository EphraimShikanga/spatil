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
        assert!(reserved_action(Some(&Action::Present), None, switching).is_none());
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
