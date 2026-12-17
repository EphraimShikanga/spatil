use super::*;

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn the_config_list_is_read_sorted_and_deduplicated() {
    let w = wanted(None, &s(&["switches", "touchpad", "switches"]));
    assert_eq!(w.kinds, vec![Kind::Touchpad, Kind::Switches]);
    assert!(!w.from_env);
    assert!(w.errors.is_empty());
}

#[test]
fn the_environment_overrides_the_config_even_when_empty() {
    let w = wanted(Some("touchscreen, power_button"), &s(&["touchpad"]));
    assert_eq!(w.kinds, vec![Kind::Touchscreen, Kind::PowerButton]);
    assert!(w.from_env);
    let none = wanted(Some(""), &s(&["touchpad"]));
    assert!(none.kinds.is_empty() && none.from_env, "an empty variable borrows nothing for the run");
}

#[test]
fn unknown_names_are_reported_and_the_rest_kept() {
    let w = wanted(None, &s(&["keyboard", "touchpad"]));
    assert_eq!(w.kinds, vec![Kind::Touchpad]);
    assert_eq!(w.errors.len(), 1);
    assert!(w.errors[0].contains("\"keyboard\"") && w.errors[0].contains("[debug] nested_devices"));
    let e = wanted(Some("mouse"), &[]);
    assert!(e.errors[0].starts_with(ENV));
}

const ALL: &[Kind] = &[Kind::Touchpad, Kind::Touchscreen, Kind::Switches, Kind::PowerButton];

#[test]
fn this_laptops_devices_are_selected_as_intended() {
    let touchpad = Props { name: "SYNA30BD:00 06CB:CE08".into(), touchpad: true, ..Default::default() };
    let trackpoint = Props { name: "SYNA30BD:00 06CB:CE08".into(), mouse: true, ..Default::default() };
    let screen = Props { name: "ELAN2513:00 04F3:2A5F".into(), touchscreen: true, ..Default::default() };
    let lid = Props { name: "Lid Switch".into(), switch: true, lid_or_tablet: true, ..Default::default() };
    let wmi = Props { name: "HP WMI hotkeys".into(), switch: true, key: true, ..Default::default() };
    let jack = Props { name: "sof-hda-dsp Mic".into(), switch: true, ..Default::default() };
    let power = Props { name: "Power Button".into(), key: true, key_power: true, ..Default::default() };
    let keyboard = Props { name: "AT Translated Set 2 keyboard".into(), key: true, keyboard: true, ..Default::default() };
    let sleep = Props { name: "Sleep Button".into(), key: true, ..Default::default() };

    assert_eq!(select(&touchpad, ALL), Some(Ok(Kind::Touchpad)));
    assert_eq!(select(&trackpoint, ALL), None, "a mouse is never even a candidate");
    assert_eq!(select(&screen, ALL), Some(Ok(Kind::Touchscreen)));
    assert_eq!(select(&lid, ALL), Some(Ok(Kind::Switches)));
    assert!(matches!(select(&wmi, ALL), Some(Err(why)) if why.contains("lid")));
    assert!(matches!(select(&jack, ALL), Some(Err(_))));
    assert_eq!(select(&power, ALL), Some(Ok(Kind::PowerButton)));
    assert_eq!(select(&keyboard, ALL), None);
    assert_eq!(select(&sleep, ALL), None);
}

#[test]
fn only_wanted_kinds_are_taken() {
    let touchpad = Props { touchpad: true, ..Default::default() };
    let lid = Props { name: "Lid Switch".into(), switch: true, lid_or_tablet: true, ..Default::default() };
    assert_eq!(select(&touchpad, &[Kind::Switches]), None);
    assert_eq!(select(&lid, &[Kind::Switches]), Some(Ok(Kind::Switches)));
    assert_eq!(select(&lid, &[]), None);
}

#[test]
fn keyboards_and_mice_are_refused_whatever_else_they_claim() {
    let odd = Props { touchpad: true, mouse: true, ..Default::default() };
    assert!(matches!(select(&odd, ALL), Some(Err(why)) if why.contains("never")));
    let keys = Props { name: "Power Button".into(), keyboard: true, key_power: true, ..Default::default() };
    assert!(matches!(select(&keys, ALL), Some(Err(_))));
}

#[test]
fn a_switch_that_also_sends_keys_is_refused() {
    let p = Props { switch: true, lid_or_tablet: true, key: true, ..Default::default() };
    assert!(matches!(select(&p, ALL), Some(Err(why)) if why.contains("keys")));
}

#[test]
fn a_power_button_needs_key_power() {
    let p = Props { name: "Power Button".into(), key: true, ..Default::default() };
    assert!(matches!(select(&p, ALL), Some(Err(why)) if why.contains("KEY_POWER")));
}

#[test]
fn capability_bitmaps_read_from_the_last_word() {
    assert!(bit_set("8000 10000000000000 0", KEY_POWER), "the power button's key map");
    assert!(!bit_set("8000 10000000000000 0", 115));
    assert!(bit_set("1", SW_LID));
    assert!(!bit_set("20", SW_LID), "SW_DOCK only");
    assert!(!bit_set("20", SW_TABLET_MODE));
    assert!(bit_set("2", SW_TABLET_MODE));
    assert!(!bit_set("", 0));
    assert!(!bit_set("0", 200), "past the end");
    assert!(!bit_set("zz", 0));
}

fn grab(k: &str) -> GrabAction<String> {
    GrabAction::Grab(k.into())
}

fn release(k: &str) -> GrabAction<String> {
    GrabAction::Release(k.into())
}

#[test]
fn devices_are_grabbed_only_while_focused() {
    let mut g = GrabState::<String>::default();
    assert!(g.added("pad".into()).is_empty(), "not focused yet");
    assert_eq!(g.focus(true), vec![grab("pad")]);
    assert!(g.focus(true).is_empty(), "a repeated focus-in does nothing");
    assert_eq!(g.focus(false), vec![release("pad")]);
    assert!(g.held().is_empty());
}

#[test]
fn the_chord_releases_until_the_next_focus_in() {
    let mut g = GrabState::<String>::default();
    g.added("pad".into());
    g.added("screen".into());
    assert_eq!(g.focus(true), vec![grab("pad"), grab("screen")]);
    assert_eq!(g.release(), vec![release("pad"), release("screen")]);
    assert!(g.release().is_empty());
    assert!(g.focus(true).is_empty(), "still focused: the chord holds");
    assert!(g.added("late".into()).is_empty(), "a device added after the chord stays free");
    assert!(g.focus(false).is_empty());
    assert_eq!(g.focus(true), vec![grab("pad"), grab("screen"), grab("late")]);
}

#[test]
fn a_device_added_while_grabbed_is_grabbed_and_a_removed_one_forgotten() {
    let mut g = GrabState::<String>::default();
    g.focus(true);
    assert_eq!(g.added("pad".into()), vec![grab("pad")]);
    assert!(g.added("pad".into()).is_empty(), "the same device twice is one device");
    g.removed(&"pad".to_string());
    assert!(g.held().is_empty());
    assert!(g.focus(false).is_empty(), "nothing left to release");
    assert!(!g.has_devices());
}

#[test]
fn a_refused_grab_is_not_held() {
    let mut g = GrabState::<String>::default();
    g.added("pad".into());
    g.focus(true);
    g.failed(&"pad".to_string());
    assert!(g.held().is_empty());
    assert!(g.focus(false).is_empty(), "nothing to release after a refused grab");
    assert_eq!(g.focus(true), vec![grab("pad")], "retried on the next focus-in");
}
