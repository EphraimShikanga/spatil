use super::*;

#[test]
fn only_the_held_modifier_counts() {
    let mods = ModifiersState { logo: true, ..Default::default() };
    assert!(held(Modifier::Logo, &mods));
    assert!(!held(Modifier::Alt, &mods));
}

#[test]
fn a_shrinking_window_keeps_the_same_fraction_under_the_pointer() {
    let (right, up) = (Vector3::unit_x(), Vector3::unit_y());
    // Grabbed 0.8 left of and 0.4 below the centre of a 1.92 x 1.08 window.
    let offset = Vector3::new(0.8, 0.4, 0.05);
    let shrunk = shrink_offset(offset, right, up, (0.5, 0.25));
    assert!((shrunk - Vector3::new(0.4, 0.1, 0.05)).magnitude() < 1e-6, "{shrunk:?}");
}
