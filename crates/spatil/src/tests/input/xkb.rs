use super::*;

#[test]
fn empty_xkb_fields_are_left_to_xkbcommon() {
    let keyboard = Keyboard {
        xkb_rules: "evdev".into(),
        xkb_layout: "us,fr".into(),
        xkb_variant: ",azerty".into(),
        xkb_options: "ctrl:nocaps,grp:alt_shift_toggle".into(),
        ..Default::default()
    };
    let xkb = xkb_config(&keyboard);
    assert_eq!((xkb.rules, xkb.model, xkb.layout, xkb.variant), ("evdev", "pc105", "us,fr", ",azerty"));
    assert_eq!(xkb.options.as_deref(), Some("ctrl:nocaps,grp:alt_shift_toggle"));
    assert_eq!(xkb_config(&Keyboard::default()).options, None);
}
