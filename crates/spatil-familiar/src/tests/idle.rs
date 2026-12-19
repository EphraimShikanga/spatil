use super::*;

fn apps(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn nobody_holding_is_no_text() {
    assert_eq!(kept_awake_text(false, &[]), None);
}

#[test]
fn keep_awake_is_you() {
    assert_eq!(kept_awake_text(true, &[]).as_deref(), Some("Kept awake by you"));
}

#[test]
fn one_app_by_name() {
    assert_eq!(kept_awake_text(false, &apps(&["Firefox"])).as_deref(), Some("Kept awake by Firefox"));
}

#[test]
fn several_are_joined_you_first_each_once() {
    let text = kept_awake_text(true, &apps(&["Firefox", "mpv", "Firefox"]));
    assert_eq!(text.as_deref(), Some("Kept awake by you, Firefox, mpv"));
}
