use super::*;
use crate::{Action, SpatilConfig, edit};

const ALL_OLD: &str = r##"
[shell]
familiar_enabled = false
familiar_corner = "top_left"
familiar_size = 72
familiar_margin = 9
familiar_color = "#010203"
familiar_clock = "digital"
familiar_accent = "#040506"
idle_ms = 1234
"##;

#[test]
fn a_file_with_only_old_names_means_the_same_as_before() {
    let shell = crate::parse(ALL_OLD).unwrap().shell;
    assert_eq!((shell.orb_enabled, shell.orb_corner.as_str(), shell.orb_clock.as_str()), (false, "top_left", "digital"));
    assert_eq!((shell.orb_size, shell.orb_margin, shell.idle_ms), (72.0, 9.0, 1234));
    assert_eq!((shell.orb_color.as_str(), shell.accent.as_str()), ("#010203", "#040506"));
    let lines = rename(&mut ALL_OLD.parse().unwrap());
    assert_eq!(lines.len(), 1, "one line for the file: {lines:?}");
    assert!(lines[0].contains("still work") && lines[0].contains("[shell] familiar_accent is now accent"), "{lines:?}");
}

#[test]
fn every_new_name_is_a_key_there_is_and_no_old_one_is() {
    let example: Table = crate::EXAMPLE_CONFIG.parse().unwrap();
    for (table, old, new) in KEYS.iter().filter(|(_, _, new)| *new != "orb_output") {
        assert!(example[*table].get(new).is_some() && example[*table].get(old).is_none(), "{new}");
    }
    assert!(rename(&mut crate::EXAMPLE_CONFIG.parse().unwrap()).is_empty());
}

#[test]
fn with_both_there_the_new_one_counts_and_is_named() {
    let text = "[shell]\norb_size = 40\nfamiliar_size = 90\n";
    assert_eq!(crate::parse(text).unwrap().shell.orb_size, 40.0);
    let lines = rename(&mut text.parse().unwrap());
    assert!(lines.len() == 1 && lines[0].contains("familiar_size is not read") && lines[0].contains("orb_size"), "{lines:?}");
}

#[test]
fn which_file_wins_does_not_depend_on_the_name_it_uses() {
    let folder = std::env::temp_dir().join(format!("spatil-old-names-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let main = folder.join("spatil.toml");
    let size = |own: &str, included: &str| {
        std::fs::write(&main, format!("include = \"more.toml\"\n[shell]\n{own} = 40\n")).unwrap();
        std::fs::write(folder.join("more.toml"), format!("[shell]\n{included} = 90\n")).unwrap();
        crate::loader::load_with_includes(&main).unwrap()["shell"]["orb_size"].as_integer()
    };
    let sizes = [("orb_size", "familiar_size"), ("familiar_size", "orb_size"), ("familiar_size", "familiar_size")].map(|(own, more)| size(own, more));
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(sizes, [Some(90); 3], "the included file wins, as it always did");
}

#[test]
fn writing_a_key_renames_the_old_one_where_it_stands() {
    let text = "# Mine\n[shell]\nidle_ms = 5000 # still\n\n# where it sits\nfamiliar_corner = \"top_left\"   # or another\nfont_size = 12\n\n[shell.commands]\naudio = \"pavucontrol\"\n\n[input]\nwalk_speed = 2.0 # slow\n";
    let out = edit::set(text, &["shell", "orb_corner"], "bottom_left".into()).unwrap();
    assert_eq!(out, text.replace("familiar_corner = \"top_left\"", "orb_corner = \"bottom_left\""));
    let both = "[shell]\nfamiliar_clock = \"analog\" # old\norb_clock = \"analog\" # new\n";
    assert_eq!(edit::set(both, &["shell", "orb_clock"], "digital".into()).unwrap(), "[shell]\norb_clock = \"digital\" # new\n");
    let other = edit::set(text, &["shell", "idle_ms"], 9.into()).unwrap();
    assert!(other.contains("familiar_corner = \"top_left\"   # or another"), "a key it doesn't write stays as it is");
}

#[test]
fn old_actions_and_commands_mean_the_new_ones() {
    assert_eq!(Action::parse("familiar"), Action::parse("agent"));
    assert!(Action::parse("agent").is_some());
    let keys: SpatilConfig = crate::parse("[keybindings]\n\"Super+u\" = \"familiar\"\n").unwrap();
    assert!(keys.compile_keybindings().values().any(|action| Some(action) == Action::parse("agent").as_ref()));
    assert_eq!((command("familiar_focus"), command("familiar_session"), command("orb_state")), ("focus_mode", "session", "orb_state"));
}
