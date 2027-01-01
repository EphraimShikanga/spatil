use super::*;

#[test]
fn partial_toml_fills_defaults() {
    let cfg: SpatilConfig = toml::from_str("[[output]]\nmatch = \"eDP-1\"\nmode = \"2560x1600\"\n").unwrap();
    assert_eq!(cfg.output[0].mode, "2560x1600");
    assert_eq!(cfg.output[0].scale, 1.0);
    assert!(cfg.output[0].enabled);
    assert_eq!(cfg.keyboard.repeat_rate, 25);
    assert_eq!(cfg.general.socket_name, "spatil-0");
}

#[test]
fn an_old_display_table_still_loads() {
    let cfg: SpatilConfig = toml::from_str("[display]\nwidth = 1234\nheight = 567\n").unwrap();
    assert!(cfg.output.is_empty());
}

#[test]
fn includes_override_the_including_file() {
    let dir = std::env::temp_dir().join(format!("spatil-cfg-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let base = dir.join("base.toml");
    std::fs::write(
        &base,
        "include = [\"over.toml\"]\n\
         [keyboard]\nrepeat_rate = 10\nrepeat_delay = 10\n\
         [keybindings]\n\"Super+q\" = \"close_window\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("over.toml"),
        "[keyboard]\nrepeat_delay = 300\n\
         [keybindings]\n\"Super+q\" = \"quit\"\n\"Super+e\" = \"exec foo\"\n",
    )
    .unwrap();

    let table = loader::load_with_includes(&base).unwrap();
    let cfg: SpatilConfig = Value::Table(table).try_into().unwrap();

    assert_eq!(cfg.keyboard.repeat_rate, 10);
    assert_eq!(cfg.keyboard.repeat_delay, 300);
    assert_eq!(cfg.keybindings["Super+q"], "quit");
    assert_eq!(cfg.keybindings["Super+e"], "exec foo");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn parse_hex_color_decodes_and_linearizes() {
    // Pure black/white survive sRGB→linear exactly.
    assert_eq!(parse_hex_color("#000000"), [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(parse_hex_color("#ffffff"), [1.0, 1.0, 1.0, 1.0]);
    // 8-digit form carries a straight (non-linearized) alpha.
    assert_eq!(parse_hex_color("#00000080")[3], 128.0 / 255.0);
    // A mid-gray must decode darker in linear space than its sRGB fraction.
    let g = parse_hex_color("#808080")[0];
    assert!(g > 0.0 && g < 0.5, "expected linearized gray, got {g}");
    // Garbage degrades to opaque black, never panics.
    assert_eq!(parse_hex_color("nope"), [0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn scene_mode_parses_case_insensitively_and_degrades() {
    assert_eq!("strata".parse(), Ok(SceneMode::Strata));
    assert_eq!("AETHER".parse(), Ok(SceneMode::Aether));
    assert_eq!(SceneMode::from_config("aether"), SceneMode::Aether);
    // Unknown / empty degrade to the default (Strata).
    assert_eq!(SceneMode::from_config("nope"), SceneMode::Strata);
    assert_eq!(SceneGraph::default().scene_mode(), SceneMode::Strata);
}

#[test]
fn nested_scene_graph_selects_mode_and_fills_defaults() {
    let cfg: SpatilConfig = toml::from_str(
        "[scene_graph]\nmode = \"aether\"\n\
         [scene_graph.aether]\nfield_depth = 1.0\n",
    )
    .unwrap();
    assert_eq!(cfg.scene_graph.scene_mode(), SceneMode::Aether);
    assert_eq!(cfg.scene_graph.aether.field_depth, 1.0);
    // Untouched sub-table keeps its defaults.
    assert_eq!(cfg.scene_graph.strata.grid_level, -0.6);
    assert_eq!(cfg.scene_graph.aether.void_color, "#0F0F11");
}

#[test]
fn gesture_speeds_fall_back_on_bad_values() {
    let cfg: SpatilConfig =
        toml::from_str("[input.gestures]\nenabled = false\npan_speed = -2.0\npinch_speed = 1.5\n").unwrap();
    assert!(!cfg.input.gestures.enabled);
    let ((pan, pinch), errors) = cfg.input.gestures.speeds();
    assert_eq!((pan, pinch), (1.0, 1.5));
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("pan_speed"));
    assert_eq!(Gestures::default().speeds().1.len(), 0);
}

#[test]
fn the_power_key_mode_parses_and_falls_back_to_the_menu() {
    let mode = |v: &str| Session { power_key: v.to_string(), ..Default::default() }.power_key_mode();
    assert_eq!(mode("menu"), (PowerKey::Menu, None));
    assert_eq!(mode("logind"), (PowerKey::Logind, None));
    let (fallback, error) = mode("Logind");
    assert_eq!(fallback, PowerKey::Menu);
    assert!(error.unwrap().contains("menu | logind"));
    assert_eq!(Session::default().power_key_mode().0, PowerKey::Menu);
}

#[test]
fn the_lid_close_mode_parses_and_falls_back_to_suspend() {
    let mode = |v: &str| Session { lid_close: v.to_string(), ..Default::default() }.lid_close_mode();
    assert_eq!(mode("suspend"), (LidClose::Suspend, None));
    assert_eq!(mode("lock"), (LidClose::Lock, None));
    assert_eq!(mode("screen_off"), (LidClose::ScreenOff, None));
    assert_eq!(mode("ignore"), (LidClose::Ignore, None));
    let (fallback, error) = mode("blank");
    assert_eq!(fallback, LidClose::Suspend);
    assert!(error.unwrap().contains("suspend | lock | screen_off | ignore"));
    assert_eq!(Session::default().lid_close_mode().0, LidClose::Suspend);
}

#[test]
fn the_docked_lid_mode_parses_and_falls_back_to_disable_panel() {
    let mode = |v: &str| Session { lid_close_docked: v.to_string(), ..Default::default() }.lid_close_docked_mode();
    assert_eq!(mode("disable_panel"), (LidCloseDocked::DisablePanel, None));
    assert_eq!(mode("lock"), (LidCloseDocked::Lock, None));
    assert_eq!(mode("suspend"), (LidCloseDocked::Suspend, None));
    assert_eq!(mode("ignore"), (LidCloseDocked::Ignore, None));
    let (fallback, error) = mode("off");
    assert_eq!(fallback, LidCloseDocked::DisablePanel);
    assert!(error.unwrap().contains("disable_panel | lock | suspend | ignore"));
    assert_eq!(Session::default().lid_close_docked_mode().0, LidCloseDocked::DisablePanel);
}

#[test]
fn keyboard_takes_variants_options_rules_and_numlock() {
    let cfg: SpatilConfig = toml::from_str(
        "[keyboard]\nxkb_layout = \"us,fr\"\nxkb_variant = \",azerty\"\n\
         xkb_options = \"ctrl:nocaps,grp:alt_shift_toggle\"\nxkb_rules = \"evdev\"\nnumlock = true\n",
    )
    .unwrap();
    let kb = &cfg.keyboard;
    assert_eq!(kb.xkb_layout, "us,fr");
    assert!(kb.numlock);
    assert_eq!((kb.xkb_rules.as_str(), kb.xkb_variant.as_str()), ("evdev", ",azerty"));
    assert_eq!(kb.xkb_options, "ctrl:nocaps,grp:alt_shift_toggle");

    let defaults = Keyboard::default();
    assert!(!defaults.numlock);
    assert_eq!((defaults.xkb_rules.as_str(), defaults.xkb_variant.as_str()), ("", ""));
}

#[test]
fn only_keymap_fields_need_a_new_keymap() {
    let old = Keyboard::default();
    let mut next = old.clone();
    next.repeat_rate = 40;
    assert!(!old.keymap_changed(&next));
    next.xkb_options = "ctrl:nocaps".into();
    assert!(old.keymap_changed(&next));
    let mut next = old.clone();
    next.numlock = true;
    assert!(old.keymap_changed(&next));
}

#[test]
fn lid_actions_are_action_strings() {
    assert_eq!(Session::lid_action("on_lid_close", ""), Ok(None));
    assert_eq!(Session::lid_action("on_lid_close", "  "), Ok(None));
    assert_eq!(Session::lid_action("on_lid_close", "lock"), Ok(Some(Action::Lock)));
    assert_eq!(
        Session::lid_action("on_lid_open", "exec notify-send hi"),
        Ok(Some(Action::Exec("notify-send hi".into())))
    );
    assert_eq!(Session::lid_action("on_lid_open", "hook dock.sh"), Ok(Some(Action::Hook("dock.sh".into()))));
    assert!(Session::lid_action("on_lid_close", "suspend").unwrap_err().contains("on_lid_close"));
}

#[test]
fn compiles_keybindings_skipping_bad_entries() {
    let cfg: SpatilConfig = toml::from_str(
        "[keybindings]\n\"Super+Return\" = \"exec alacritty\"\n\"Bogus+zzz\" = \"quit\"\n",
    )
    .unwrap();
    let compiled = cfg.compile_keybindings();
    assert_eq!(compiled.len(), 5, "the one that is right, the tap on Super and the magnifier's three");
    assert!(compiled.values().any(|a| matches!(a, Action::Exec(_))));
}

#[test]
fn a_tap_on_super_opens_the_drawer_unless_the_table_says_otherwise() {
    let tap = |table: &str| {
        let config: SpatilConfig = toml::from_str(table).unwrap();
        config.compile_keybindings().get(&KeyCombo::parse("Super").unwrap()).cloned()
    };
    assert_eq!(tap(""), Some(Action::AppDrawer));
    assert_eq!(tap("[keybindings]\n\"Super+q\" = \"close_window\"\n"), Some(Action::AppDrawer));
    assert_eq!(tap("[keybindings]\n\"Super\" = \"none\"\n"), None);
    assert_eq!(tap("[keybindings]\n\"win\" = \"none\"\n"), None);
    assert_eq!(tap("[keybindings]\n\"Super\" = \"exec fuzzel\"\n"), Some(Action::Exec("fuzzel".into())));
    assert_eq!(tap("[keybindings]\n\"Super\" = \"a_typo\"\n"), None);
    assert_eq!(tap("[shell]\norb_enabled = false\n"), None);
    assert_eq!(tap("[shell]\norb_enabled = false\n[keybindings]\n\"Super\" = \"exec fuzzel\"\n"), Some(Action::Exec("fuzzel".into())));
}

#[test]
fn the_magnifier_keeps_its_keys_unless_the_table_gives_them_away() {
    let larger = Action::Magnifier(Magnify::Larger);
    let on = |table: &str, keys: &str| {
        let config: SpatilConfig = toml::from_str(table).unwrap();
        config.compile_keybindings().get(&KeyCombo::parse(keys).unwrap()).cloned()
    };
    assert_eq!(on("", "Super+Alt+equal"), Some(larger.clone()));
    assert_eq!(on("[keybindings]\n\"Super+q\" = \"close_window\"\n", "Super+Alt+equal"), Some(larger.clone()));
    assert_eq!(on("[keybindings]\n\"Alt+Super+equal\" = \"none\"\n", "Super+Alt+equal"), None);
    assert_eq!(on("[keybindings]\n\"Super+Alt+equal\" = \"quit\"\n", "Super+Alt+equal"), Some(Action::Quit));
    let moved = "[keybindings]\n\"F7\" = \"magnifier larger\"\n";
    assert_eq!((on(moved, "F7"), on(moved, "Super+Alt+equal")), (Some(larger), None));
    assert_eq!(on(moved, "Super+Alt+0"), Some(Action::Magnifier(Magnify::Off)));
    assert_eq!(Action::parse("magnifier"), None);
    assert_eq!(Action::parse("magnifier sideways"), None);
}

/// The shipped example is both our documentation and what first-run writes, so
/// a key that drifts from its default silently lies to every new user.
#[test]
fn the_shipped_example_config_matches_the_built_in_defaults() {
    let example: SpatilConfig = toml::from_str(EXAMPLE_CONFIG).expect("assets/spatil.toml");
    let defaults = SpatilConfig::default();

    assert_eq!(example.input.world_modifier, defaults.input.world_modifier);
    assert_eq!(example.input.look_speed, defaults.input.look_speed);
    assert_eq!(example.input.walk_speed, defaults.input.walk_speed);
    assert_eq!(example.input.travel, defaults.input.travel);
    assert_eq!(example.input.invert_scroll, defaults.input.invert_scroll);
    assert_eq!(example.input.drag_depth_speed, defaults.input.drag_depth_speed);
    assert_eq!(example.input.focus_border_color, defaults.input.focus_border_color);
    assert_eq!(example.input.focus_border_width, defaults.input.focus_border_width);
    assert_eq!(example.animation.damping, defaults.animation.damping);
    assert_eq!(example.animation.spring_stiffness, defaults.animation.spring_stiffness);
    assert_eq!(example.animation.spring_damping, defaults.animation.spring_damping);
    assert_eq!(example.animation.tether_stiffness, defaults.animation.tether_stiffness);
    assert_eq!(example.session.lock_command, defaults.session.lock_command);
    assert_eq!(example.session.lock_before_sleep, defaults.session.lock_before_sleep);
    assert_eq!(example.session.ask_apps, defaults.session.ask_apps);
    assert_eq!(example.session.power_key, defaults.session.power_key);
    assert_eq!(example.session.on_lid_close, defaults.session.on_lid_close);
    assert_eq!(example.session.on_lid_open, defaults.session.on_lid_open);
    assert_eq!(example.night_light, defaults.night_light);
    assert_eq!(example.input.gestures, defaults.input.gestures);
    assert_eq!(example.workspaces, defaults.workspaces);
    assert_eq!((&example.search, &example.timer), (&defaults.search, &defaults.timer));
    let feel = |c: &SpatilConfig| [c.input.tap_ms, c.input.hold_ms, c.input.choice_dim, c.input.volume_step, c.animation.travel_ms, c.animation.drawer_ms, c.shell.drawer_dim, c.shell.hint_ms, c.shell.label_ms];
    assert_eq!(feel(&example), feel(&defaults));

    // A subset, not equality: the example may demo extra bindings. What must not
    // happen is a default going undocumented, or documented differently.
    for (combo, action) in &defaults.keybindings {
        assert_eq!(
            example.keybindings.get(combo),
            Some(action),
            "default binding {combo:?} = {action:?} is missing or wrong in assets/spatil.toml"
        );
    }
}

#[test]
fn media_keys_are_bound_by_default_and_lock_yields_to_an_own_shell() {
    let defaults = SpatilConfig::default().compile_keybindings();
    let bound = |name: &str| defaults.get(&KeyCombo::parse(name).unwrap()).cloned();
    assert_eq!(bound("XF86AudioRaiseVolume"), Some(Action::Volume(keybindings::Adjust::Increase)));
    assert_eq!(bound("XF86AudioMute"), Some(Action::VolumeMute));
    assert_eq!(bound("XF86AudioMicMute"), Some(Action::MicMute));
    assert_eq!(bound("XF86MonBrightnessDown"), Some(Action::Brightness(keybindings::Adjust::Decrease)));
    assert_eq!(bound("XF86AudioPlay"), Some(Action::Media(MediaCommand::PlayPause)));
    assert_eq!(bound("XF86AudioPrev"), Some(Action::Media(MediaCommand::Previous)));
    assert_eq!(bound("Super+l"), Some(Action::Lock));
    assert_eq!(bound("Alt+Tab"), Some(Action::FocusNext));
    assert_eq!(bound("Alt+Shift+Tab"), Some(Action::FocusPrev));
    let own: SpatilConfig = toml::from_str("[shell]\norb_enabled = false\n").unwrap();
    let own = own.compile_keybindings();
    assert!(!own.values().any(|a| *a == Action::Lock), "Super+L belongs to the user's own shell");
    assert!(own.values().any(|a| *a == Action::VolumeMute), "media keys stay bound");
}

#[test]
fn every_documented_action_and_modifier_actually_parses() {
    let example: SpatilConfig = toml::from_str(EXAMPLE_CONFIG).expect("assets/spatil.toml");
    let compiled = example.compile_keybindings();
    assert_eq!(
        compiled.len(),
        example.keybindings.len(),
        "a shipped keybinding failed to compile"
    );
    assert_eq!(example.input.modifier(), Modifier::Logo);
}

#[test]
fn the_output_model_parses_and_falls_back_to_continuous() {
    let mode = |v: &str| Outputs { model: v.to_string(), ..Default::default() }.model_mode();
    assert_eq!(mode("continuous"), (OutputModel::Continuous, None));
    assert_eq!(mode("independent"), (OutputModel::Independent, None));
    assert_eq!(mode("mirror"), (OutputModel::Mirror, None));
    let (fallback, error) = mode("wall");
    assert_eq!(fallback, OutputModel::Continuous);
    assert!(error.unwrap().contains("continuous | independent | mirror"));
}

#[test]
fn the_primary_is_only_outputs_primary() {
    let mut config = SpatilConfig::default();
    assert_eq!(config.primary_connector(), None);
    config.outputs.primary = " DP-1 ".to_string();
    assert_eq!(config.primary_connector(), Some("DP-1"));
}

#[test]
fn an_old_output_table_is_refused() {
    assert!(toml::from_str::<SpatilConfig>("[output]\nmode = \"auto\"\n").is_err());
}

#[test]
fn output_entries_match_by_connector_or_edid() {
    let cfg: SpatilConfig = toml::from_str(
        "[[output]]\nmatch = \"DP-1\"\nposition = [1920, 0]\nscale = 1.25\n\
         [[output]]\nmake = \"HP\"\nmodel = \"HP E243m\"\ntransform = \"90\"\nenabled = false\n\
         [[output]]\nmode = \"1280x720\"\n",
    )
    .unwrap();
    let dp = Monitor { connector: "DP-1", make: "Dell", model: "U2720Q", serial: "" };
    let hp = Monitor { connector: "HDMI-A-1", make: "hp", model: "HP E243m", serial: "CN123" };
    let other = Monitor { connector: "DP-2", make: "LG", model: "27GL", serial: "" };
    let entry = cfg.output_for(&dp).unwrap();
    assert_eq!(entry.position, Some([1920, 0]));
    assert_eq!(entry.scale, 1.25);
    let entry = cfg.output_for(&hp).unwrap();
    assert_eq!(entry.transform_mode(), (OutputTransform::Rotate90, None));
    assert!(!entry.enabled);
    assert!(cfg.output_for(&other).is_none(), "an entry that names no monitor matches none");
}

#[test]
fn the_first_matching_entry_wins() {
    let cfg: SpatilConfig =
        toml::from_str("[[output]]\nmatch = \"dp-1\"\nmode = \"a\"\n[[output]]\nmatch = \"DP-1\"\nmode = \"b\"\n").unwrap();
    let dp = Monitor { connector: "DP-1", ..Monitor::default() };
    assert_eq!(cfg.output_for(&dp).unwrap().mode, "a");
}

#[test]
fn an_integer_scale_reads_as_a_number() {
    let cfg: SpatilConfig = toml::from_str("[[output]]\nmatch = \"eDP-1\"\nscale = 2\n").unwrap();
    assert_eq!(cfg.output[0].clamped_scale(), 2.0);
    let wild = OutputEntry { scale: 40.0, ..OutputEntry::default() };
    assert_eq!(wild.clamped_scale(), 4.0);
}

#[test]
fn transforms_parse_and_say_which_swap_axes() {
    for t in OutputTransform::ALL {
        assert_eq!(OutputTransform::parse(t.as_str()), Some(t));
    }
    assert!(OutputTransform::Rotate90.swaps_axes());
    assert!(OutputTransform::Flipped270.swaps_axes());
    assert!(!OutputTransform::Rotate180.swaps_axes());
    let bad = OutputEntry { transform: "sideways".into(), ..OutputEntry::default() };
    let (fallback, error) = bad.transform_mode();
    assert_eq!(fallback, OutputTransform::Normal);
    assert!(error.unwrap().contains("flipped-270"));
}

#[test]
fn workspace_distances_keep_a_gap_between_joining_and_leaving() {
    let read = |text: &str| toml::from_str::<SpatilConfig>(text).unwrap().workspaces.checked();
    assert_eq!(read(""), (Workspaces::default(), vec![]));
    let (kept, errors) = read("[workspaces]\ncircle_size = 2\njoin = 0.3\nleave = 0.5\nmerge = 0.5\nsplit = 0.3");
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!((kept.circle_size, kept.join, kept.leave, kept.merge, kept.split), (2.0, 0.3, 0.5, 0.5, 0.3));
    let (kept, errors) = read("[workspaces]\njoin = 1.5\nunpair = 0.2\nmerge = 0.0\nsplit = 0.4");
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(kept.leave > kept.join && kept.unpair > kept.pair && kept.split < kept.merge, "{kept:?}");
    let (kept, errors) = read("[workspaces]\ncircle_size = -1\npair = nan\nmerge = inf");
    assert_eq!((kept, errors.len()), (Workspaces::default(), 3));
}
