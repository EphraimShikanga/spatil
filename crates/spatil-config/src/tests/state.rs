use super::*;

#[test]
fn an_empty_state_round_trips_and_omits_unset_fields() {
    let state = SessionState::default();
    let body = toml::to_string(&state).expect("serialize");
    assert!(
        !body.contains("familiar_corner"),
        "an unset override must not be written: {body:?}"
    );
    let back: SessionState = toml::from_str(&body).expect("parse");
    assert!(back.shell.familiar_corner.is_none());
}

#[test]
fn a_set_corner_round_trips() {
    let mut state = SessionState::default();
    state.shell.familiar_corner = Some("top_left".to_string());
    let body = toml::to_string(&state).expect("serialize");
    let back: SessionState = toml::from_str(&body).expect("parse");
    assert_eq!(back.shell.familiar_corner.as_deref(), Some("top_left"));
}

#[test]
fn an_unknown_key_is_tolerated_rather_than_fatal() {
    let back: SessionState =
        toml::from_str("[shell]\nfamiliar_corner = \"top_right\"\n").expect("parse");
    assert_eq!(back.shell.familiar_corner.as_deref(), Some("top_right"));
    assert!(toml::from_str::<SessionState>("").is_ok(), "an empty file is valid");
}
