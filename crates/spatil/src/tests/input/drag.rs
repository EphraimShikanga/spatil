use super::*;

#[test]
fn only_the_held_modifier_counts() {
    let mods = ModifiersState { logo: true, ..Default::default() };
    assert!(held(Modifier::Logo, &mods));
    assert!(!held(Modifier::Alt, &mods));
}
