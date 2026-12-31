use super::*;

#[test]
fn an_empty_state_round_trips_and_omits_unset_fields() {
    let state = SessionState::default();
    let body = toml::to_string(&state).expect("serialize");
    assert!(
        !body.contains("orb_corner"),
        "an unset override must not be written: {body:?}"
    );
    let back: SessionState = toml::from_str(&body).expect("parse");
    assert!(back.shell.orb_corner.is_none());
}

#[test]
fn a_set_corner_round_trips() {
    let mut state = SessionState::default();
    state.shell.orb_corner = Some("top_left".to_string());
    let body = toml::to_string(&state).expect("serialize");
    let back: SessionState = toml::from_str(&body).expect("parse");
    assert_eq!(back.shell.orb_corner.as_deref(), Some("top_left"));
}

#[test]
fn an_unknown_key_is_tolerated_rather_than_fatal() {
    let back: SessionState =
        toml::from_str("[shell]\nno_such_key = 1\norb_corner = \"top_right\"\n").expect("parse");
    assert_eq!(back.shell.orb_corner.as_deref(), Some("top_right"));
    assert!(toml::from_str::<SessionState>("").is_ok(), "an empty file is valid");
}

#[test]
fn what_an_older_spatil_saved_is_read_and_written_under_the_new_names() {
    let old = "[shell]\nfamiliar_corner = \"top_right\"\nfamiliar_output = \"DP-1\"\npinned_apps = [\"org.gnome.Nautilus\"]\n";
    let state = SessionState::read(old).unwrap();
    assert_eq!((state.shell.orb_corner.as_deref(), state.shell.orb_output.as_deref()), (Some("top_right"), Some("DP-1")));
    let body = toml::to_string(&state).unwrap();
    assert!(!body.contains("familiar") && body.contains("orb_corner") && body.contains("org.gnome.Nautilus"), "{body}");
}
