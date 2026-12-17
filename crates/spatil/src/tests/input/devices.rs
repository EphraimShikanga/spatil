use super::*;

#[test]
fn the_shipped_example_config_matches_the_default_devices() {
    let example: spatil_config::SpatilConfig = toml::from_str(spatil_config::EXAMPLE_CONFIG).unwrap();
    let (devices, errors) = DeviceSettings::from_config(&example.input);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(devices, DeviceSettings::from_config(&Default::default()).0);
}

fn table(text: &str) -> Table {
    toml::from_str(text).unwrap()
}

#[test]
fn an_empty_touchpad_section_only_turns_tap_on() {
    let (s, errors) = touchpad_settings(&Table::new());
    assert!(errors.is_empty());
    assert_eq!(s, PointerSettings { tap: Some(true), ..Default::default() });
}

#[test]
fn an_empty_mouse_section_leaves_every_default() {
    let (s, errors) = mouse_settings(&Table::new());
    assert!(errors.is_empty());
    assert_eq!(s, PointerSettings::default());
}

#[test]
fn tap_off_is_honoured() {
    let (s, _) = touchpad_settings(&table("tap = false"));
    assert_eq!(s.tap, Some(false));
}

#[test]
fn every_touchpad_key_maps() {
    let (s, errors) = touchpad_settings(&table(
        r#"
            tap = true
            tap_button_map = "lmr"
            tap_drag = false
            tap_drag_lock = true
            natural_scroll = true
            scroll_method = "edge"
            click_method = "button_areas"
            accel_profile = "flat"
            accel_speed = -0.5
            disable_while_typing = false
            middle_emulation = true
            left_handed = true
            disable_on_external_mouse = true
            "#,
    ));
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        s,
        PointerSettings {
            tap: Some(true),
            tap_button_map: Some(TapMap::Lmr),
            tap_drag: Some(false),
            tap_drag_lock: Some(true),
            natural_scroll: Some(true),
            scroll_method: Some(ScrollMethod::Edge),
            click_method: Some(ClickMethod::ButtonAreas),
            accel_profile: Some(AccelProfile::Flat),
            accel_speed: Some(-0.5),
            disable_while_typing: Some(false),
            middle_emulation: Some(true),
            left_handed: Some(true),
            disable_on_external_mouse: Some(true),
        }
    );
}

#[test]
fn scroll_none_and_two_finger_parse() {
    assert_eq!(touchpad_settings(&table(r#"scroll_method = "none""#)).0.scroll_method, Some(ScrollMethod::None));
    assert_eq!(
        touchpad_settings(&table(r#"scroll_method = "two_finger""#)).0.scroll_method,
        Some(ScrollMethod::TwoFinger)
    );
}

#[test]
fn a_bad_entry_is_reported_and_the_rest_still_applies() {
    let (s, errors) = touchpad_settings(&table(
        r#"
            tap_button_map = "rlm"
            natural_scroll = "yes"
            accel_speed = 1.5
            tapp = true
            accel_profile = "flat"
            "#,
    ));
    assert_eq!(errors.len(), 4, "{errors:?}");
    assert!(errors.iter().any(|e| e.contains("tap_button_map") && e.contains("lrm | lmr")));
    assert!(errors.iter().any(|e| e.contains("natural_scroll")));
    assert!(errors.iter().any(|e| e.contains("accel_speed")));
    assert!(errors.iter().any(|e| e.contains("unknown key \"tapp\"")));
    assert_eq!(s.tap_button_map, None);
    assert_eq!(s.natural_scroll, None);
    assert_eq!(s.accel_speed, None);
    assert_eq!(s.accel_profile, Some(AccelProfile::Flat));
    assert_eq!(s.tap, Some(true), "the tap default survives errors elsewhere");
}

#[test]
fn values_are_case_sensitive_words() {
    let (s, errors) = touchpad_settings(&table(r#"click_method = "ClickFinger""#));
    assert_eq!(errors.len(), 1);
    assert_eq!(s.click_method, None);
}

#[test]
fn an_integer_speed_is_a_speed() {
    let (s, errors) = mouse_settings(&table("accel_speed = 1"));
    assert!(errors.is_empty());
    assert_eq!(s.accel_speed, Some(1.0));
}

#[test]
fn touchpad_keys_are_not_mouse_keys() {
    let (s, errors) = mouse_settings(&table("tap = true\nnatural_scroll = true\nscroll_method = \"edge\""));
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors.iter().all(|e| e.starts_with("[input.mouse] unknown key")));
    assert_eq!(s, PointerSettings { natural_scroll: Some(true), ..Default::default() });
}

#[test]
fn config_sections_reach_the_settings() {
    let cfg: spatil_config::SpatilConfig = toml::from_str(
        "[input]\nworld_modifier = \"Alt\"\n[input.touchpad]\nnatural_scroll = false\n[input.mouse]\nleft_handed = true\n",
    )
    .unwrap();
    let (s, errors) = DeviceSettings::from_config(&cfg.input);
    assert!(errors.is_empty());
    assert_eq!(s.touchpad.natural_scroll, Some(false));
    assert_eq!(s.touchpad.tap, Some(true));
    assert_eq!(s.mouse.left_handed, Some(true));
    assert_eq!(cfg.input.world_modifier, "Alt");
}

#[test]
fn classes_go_touchpad_mouse_touchscreen() {
    let t = |tap_fingers, pointer, touch| DeviceTraits { tap_fingers, pointer, touch, ..Default::default() };
    assert_eq!(classify(t(3, true, false)), DeviceClass::Touchpad);
    assert_eq!(classify(t(0, true, false)), DeviceClass::Mouse, "trackpoints and mice");
    assert_eq!(classify(t(0, false, true)), DeviceClass::Touchscreen);
    assert_eq!(classify(DeviceTraits { keyboard: true, ..Default::default() }), DeviceClass::Keyboard);
    assert_eq!(classify(DeviceTraits { switch: true, ..Default::default() }), DeviceClass::Switch);
    assert_eq!(classify(DeviceTraits::default()), DeviceClass::Other);
}
