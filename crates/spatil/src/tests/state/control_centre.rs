use super::*;

fn mods(ctrl: bool, shift: bool) -> ModifiersState {
    ModifiersState { ctrl, shift, ..Default::default() }
}

#[test]
fn a_key_with_ctrl_is_no_key_for_a_panel() {
    let plain = mods(false, false);
    assert_eq!(panel_key(Keysym::Tab, &plain), Some(PanelKey::Next));
    assert_eq!(panel_key(Keysym::Tab, &mods(false, true)), Some(PanelKey::Previous));
    assert_eq!(panel_key(Keysym::space, &plain), Some(PanelKey::Press));
    assert_eq!(panel_key(Keysym::F10, &mods(false, true)), Some(PanelKey::Menu));
    for (sym, mods) in [(Keysym::Tab, mods(true, false)), (Keysym::F10, plain), (Keysym::a, plain)] {
        assert_eq!(panel_key(sym, &mods), None, "{sym:?}");
    }
}

#[test]
fn only_what_moves_or_deletes_repeats() {
    for sym in [Keysym::Tab, Keysym::Left, Keysym::KP_Down, Keysym::BackSpace] {
        assert!(repeats(sym), "{sym:?}");
    }
    for sym in [Keysym::Return, Keysym::space, Keysym::Delete, Keysym::a, Keysym::Escape] {
        assert!(!repeats(sym), "{sym:?}");
    }
}
