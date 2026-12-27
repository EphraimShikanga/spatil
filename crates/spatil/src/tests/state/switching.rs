use super::*;

#[test]
fn the_switch_stays_open_while_its_modifier_is_held() {
    let mut mods = ModifiersState { alt: true, shift: true, ..Default::default() };
    let start = held(&mods);
    assert!(start.still(&held(&mods)));
    mods.shift = false;
    assert!(start.still(&held(&mods)), "letting go of Shift keeps it open");
    mods.alt = false;
    assert!(!start.still(&held(&mods)));
    assert!(!Held::default().still(&held(&ModifiersState::default())), "an unmodified binding commits at once");
}
