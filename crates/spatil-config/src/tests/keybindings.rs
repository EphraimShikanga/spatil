use super::*;
use xkbcommon::xkb::keysyms;

#[test]
fn parses_modifiers_and_named_key() {
    let combo = KeyCombo::parse("Super+Shift+Return").unwrap();
    assert!(combo.logo && combo.shift && !combo.ctrl && !combo.alt);
    assert_eq!(combo.sym, keysyms::KEY_Return);
}

#[test]
fn modifier_aliases_and_case_insensitive() {
    let a = KeyCombo::parse("mod4+ctrl+q").unwrap();
    let b = KeyCombo::parse("SUPER+Control+Q").unwrap();
    assert_eq!(a, b);
    assert!(a.logo && a.ctrl);
}

#[test]
fn uppercase_letters_fold_to_lowercase() {
    let combo = KeyCombo::parse("Super+Q").unwrap();
    assert_eq!(combo.sym, keysyms::KEY_q);
    assert!(!combo.shift);
}

#[test]
fn rejects_unknown_key_and_modifier() {
    assert!(KeyCombo::parse("Super+Nonsense123Key").is_none());
    assert!(KeyCombo::parse("Hyper+q").is_none());
}

#[test]
fn action_parsing() {
    assert_eq!(
        Action::parse("exec alacritty -e vim"),
        Some(Action::Exec("alacritty -e vim".to_string()))
    );
    assert_eq!(Action::parse("close_window"), Some(Action::CloseWindow));
    assert_eq!(Action::parse("minimize"), Some(Action::Minimize));
    assert_eq!(Action::parse("focus_next"), Some(Action::FocusNext));
    assert_eq!(Action::parse("focus_prev"), Some(Action::FocusPrev));
    assert_eq!(Action::parse("quit"), Some(Action::Quit));
    assert_eq!(Action::parse("change_vt 2"), Some(Action::ChangeVt(2)));
    assert_eq!(Action::parse("change_vt x"), None);
    assert_eq!(
        Action::parse("hook place_next.py 2"),
        Some(Action::Hook("place_next.py 2".to_string()))
    );
    assert_eq!(Action::parse("exec   "), None);
    assert_eq!(Action::parse("hook  "), None);
    assert_eq!(Action::parse("frobnicate"), None);
}

#[test]
fn world_interaction_actions_parse() {
    assert_eq!(Action::parse("focus left"), Some(Action::Focus(Direction::Left)));
    assert_eq!(
        Action::parse("move_window down"),
        Some(Action::MoveWindow(Direction::Down))
    );
    assert_eq!(Action::parse("step closer"), Some(Action::Step(Adjust::Increase)));
    assert_eq!(Action::parse("step back"), Some(Action::Step(Adjust::Decrease)));
    assert_eq!(Action::parse("look up"), Some(Action::Look(Adjust::Increase)));
    assert_eq!(Action::parse("look down"), Some(Action::Look(Adjust::Decrease)));
    assert_eq!(Action::parse("toggle_group"), Some(Action::ToggleGroup));
    assert_eq!(Action::parse("agent"), Some(Action::Agent));
    assert_eq!(Action::parse("tile_floor"), Some(Action::TileFloor));
    assert_eq!(Action::parse("fullscreen"), Some(Action::Fullscreen));
    assert_eq!(Action::parse("reset_view"), Some(Action::ResetView));
    assert_eq!(
        Action::parse("set_scene aether"),
        Some(Action::SetScene(SceneMode::Aether))
    );
    assert_eq!(Action::parse("next_workspace"), Some(Action::NextVillage));
    assert_eq!(Action::parse("prev_workspace"), Some(Action::PrevVillage));
    assert_eq!(Action::parse("workspace_menu"), Some(Action::WorkspaceMenu));
    assert_eq!(Action::parse("workspace 3"), Some(Action::Village(3)));
    assert_eq!(Action::parse("next_monitor"), Some(Action::NextMonitor));
    // Unknown arguments are rejected rather than silently defaulted.
    assert_eq!(Action::parse("workspace"), None);
    assert_eq!(Action::parse("workspace 0"), None);
    assert_eq!(Action::parse("workspace home"), None);
    assert_eq!(Action::parse("focus sideways"), None);
    assert_eq!(Action::parse("step sideways"), None);
    assert_eq!(Action::parse("set_scene nope"), None);
}

#[test]
fn media_key_actions_parse() {
    assert_eq!(Action::parse("volume up"), Some(Action::Volume(Adjust::Increase)));
    assert_eq!(Action::parse("volume down"), Some(Action::Volume(Adjust::Decrease)));
    assert_eq!(Action::parse("volume mute"), Some(Action::VolumeMute));
    assert_eq!(Action::parse("mic mute"), Some(Action::MicMute));
    assert_eq!(Action::parse("layout next"), Some(Action::Layout(LayoutStep::Next)));
    assert_eq!(Action::parse("layout prev"), Some(Action::Layout(LayoutStep::Prev)));
    assert_eq!(Action::parse("layout sideways"), None);
    assert_eq!(Action::parse("layout"), None);
    assert_eq!(Action::parse("brightness up"), Some(Action::Brightness(Adjust::Increase)));
    assert_eq!(Action::parse("brightness down"), Some(Action::Brightness(Adjust::Decrease)));
    assert_eq!(Action::parse("lock"), Some(Action::Lock));
    assert_eq!(Action::parse("screenshot"), Some(Action::Screenshot(Shot::View)));
    assert_eq!(Action::parse("screenshot area"), Some(Action::Screenshot(Shot::Area)));
    assert_eq!(Action::parse("screenshot window"), Some(Action::Screenshot(Shot::Window)));
    assert_eq!(Action::parse("screenshot workspace"), Some(Action::Screenshot(Shot::Workspace)));
    assert_eq!(Action::parse("screenshot everything"), None);
    assert_eq!(Action::parse("bug_bundle"), Some(Action::BugBundle));
    assert_eq!(Action::parse("stop_sharing"), Some(Action::StopSharing));
    assert_eq!(Action::parse("record"), Some(Action::Record));
    assert_eq!(Action::parse("screen_off"), Some(Action::ScreenOff));
    assert_eq!(Action::parse("media play_pause"), Some(Action::Media(MediaCommand::PlayPause)));
    assert_eq!(Action::parse("media pause"), Some(Action::Media(MediaCommand::Pause)));
    assert_eq!(Action::parse("media play"), Some(Action::Media(MediaCommand::Play)));
    assert_eq!(Action::parse("media next"), Some(Action::Media(MediaCommand::Next)));
    assert_eq!(Action::parse("media previous"), Some(Action::Media(MediaCommand::Previous)));
    assert_eq!(Action::parse("media stop"), Some(Action::Media(MediaCommand::Stop)));
    assert_eq!(Action::parse("media rewind"), None);
    assert_eq!(Action::parse("media"), None);
    assert_eq!(Action::parse("mic up"), None);
    assert_eq!(Action::parse("volume loud"), None);
}

#[test]
fn xf86_media_keysyms_parse() {
    for (name, sym) in [
        ("XF86AudioRaiseVolume", keysyms::KEY_XF86AudioRaiseVolume),
        ("XF86AudioLowerVolume", keysyms::KEY_XF86AudioLowerVolume),
        ("XF86AudioMute", keysyms::KEY_XF86AudioMute),
        ("XF86AudioMicMute", keysyms::KEY_XF86AudioMicMute),
        ("XF86MonBrightnessUp", keysyms::KEY_XF86MonBrightnessUp),
        ("XF86MonBrightnessDown", keysyms::KEY_XF86MonBrightnessDown),
        ("XF86AudioPlay", keysyms::KEY_XF86AudioPlay),
        ("XF86AudioPause", keysyms::KEY_XF86AudioPause),
        ("XF86AudioNext", keysyms::KEY_XF86AudioNext),
        ("XF86AudioPrev", keysyms::KEY_XF86AudioPrev),
        ("XF86AudioStop", keysyms::KEY_XF86AudioStop),
    ] {
        let combo = KeyCombo::parse(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(combo.sym, sym, "{name}");
        assert!(!(combo.ctrl || combo.alt || combo.shift || combo.logo), "{name}");
    }
    let lock = KeyCombo::parse("Super+L").unwrap();
    assert_eq!((lock.sym, lock.logo, lock.shift), (keysyms::KEY_l, true, false));
    assert_ne!(lock, KeyCombo::parse("Super+Shift+l").unwrap(), "Shift makes it another chord");
}

#[test]
fn modifier_aliases_resolve() {
    assert_eq!(Modifier::parse("Mod4"), Some(Modifier::Logo));
    assert_eq!(Modifier::parse("control"), Some(Modifier::Ctrl));
    assert_eq!(Modifier::parse("hyper"), None);
}

#[test]
fn a_modifier_alone_is_a_tap_on_either_side_of_it() {
    let tap = KeyCombo::parse("Super").unwrap();
    assert!(!tap.logo && !tap.ctrl && !tap.alt && !tap.shift);
    assert_eq!(KeyCombo::tap(keysyms::KEY_Super_L), Some(tap));
    assert_eq!(KeyCombo::tap(keysyms::KEY_Super_R), Some(tap));
    assert_eq!(KeyCombo::tap(keysyms::KEY_Alt_R), KeyCombo::parse("alt"));
    assert_eq!(KeyCombo::tap(keysyms::KEY_ISO_Level3_Shift), None);
    assert_eq!(KeyCombo::tap(keysyms::KEY_q), None);
    assert_ne!(KeyCombo::parse("Super"), KeyCombo::parse("Super+q"));
    assert_eq!(Action::parse("app_drawer"), Some(Action::AppDrawer));
    assert_eq!(Action::parse("control_centre"), Some(Action::ControlCentre));
}

#[test]
fn alt_print_is_print_though_the_keyboard_calls_it_sysrq() {
    let bound = KeyCombo::parse("Alt+Print").unwrap();
    let pressed = KeyCombo { ctrl: false, alt: true, shift: false, logo: false, sym: keysyms::KEY_Sys_Req }.normalized();
    assert_eq!(bound, pressed);
    assert_ne!(bound, KeyCombo::parse("Print").unwrap());
}
