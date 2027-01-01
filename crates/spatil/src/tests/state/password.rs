use super::*;

fn composing(locale: &str) -> Option<Compose> {
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let table = compose::Table::new_from_locale(&context, std::ffi::OsStr::new(locale), compose::COMPILE_NO_FLAGS).ok()?;
    Some(Compose::new(&table, compose::STATE_NO_FLAGS))
}

fn typed(state: &mut Option<Compose>, keys: &[u32]) -> String {
    keys.iter().filter_map(|key| letter(state.as_mut(), Keysym::new(*key))).collect()
}

#[test]
fn an_accent_waits_for_its_letter() {
    let Some(state) = composing("en_US.UTF-8") else { return };
    let mut state = Some(state);
    assert_eq!(typed(&mut state, &[keysyms::KEY_dead_acute, keysyms::KEY_e]), "é");
    assert_eq!(typed(&mut state, &[keysyms::KEY_a, keysyms::KEY_exclam]), "a!");
    assert_eq!(typed(&mut state, &[keysyms::KEY_dead_acute]), "");
    state.as_mut().unwrap().reset();
    assert_eq!(typed(&mut state, &[keysyms::KEY_e]), "e", "what was forgotten isn't added to the next");
}

#[test]
fn without_a_table_every_key_is_itself() {
    assert_eq!(typed(&mut None, &[keysyms::KEY_a, keysyms::KEY_eacute, keysyms::KEY_F5]), "aé");
}

/// Nothing that opens, moves or ends something may run from under the question.
#[test]
fn only_harmless_shortcuts_work_meanwhile() {
    use spatil_config::keybindings::Adjust;
    for action in [Action::Lock, Action::ChangeVt(3), Action::Volume(Adjust::Increase), Action::VolumeMute] {
        assert!(works_meanwhile(&action), "{action:?}");
    }
    for action in [Action::CloseWindow, Action::Quit, Action::Exec("x".into()), Action::AppDrawer, Action::Fullscreen, Action::Record] {
        assert!(!works_meanwhile(&action), "{action:?}");
    }
}
