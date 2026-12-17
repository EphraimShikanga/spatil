use super::*;

fn props(pairs: &[(&str, Value<'static>)]) -> HashMap<String, OwnedValue> {
    pairs
        .iter()
        .filter_map(|(k, v)| {
            OwnedValue::try_from(v.clone())
                .ok()
                .map(|v| (k.to_string(), v))
        })
        .collect()
}

fn tree(children: Vec<DbusMenuNode>) -> DbusMenuNode {
    DbusMenuNode {
        children,
        ..Default::default()
    }
}

fn sep() -> DbusMenuNode {
    DbusMenuNode {
        separator: true,
        ..Default::default()
    }
}

fn labelled(name: &str) -> DbusMenuNode {
    DbusMenuNode {
        label: name.to_string(),
        ..Default::default()
    }
}

#[test]
fn leading_and_trailing_separators_are_dropped() {
    let mut node = tree(vec![sep(), labelled("One"), sep()]);
    tidy(&mut node);
    assert_eq!(node.children.len(), 1);
    assert_eq!(node.children[0].label, "One");
}

#[test]
fn repeated_separators_collapse_to_one() {
    let mut node = tree(vec![labelled("One"), sep(), sep(), sep(), labelled("Two")]);
    tidy(&mut node);
    let kinds: Vec<bool> = node.children.iter().map(|c| c.separator).collect();
    assert_eq!(kinds, vec![false, true, false]);
}

#[test]
fn a_menu_of_only_separators_ends_up_empty() {
    let mut node = tree(vec![sep(), sep()]);
    tidy(&mut node);
    assert!(node.children.is_empty());
}

#[test]
fn separators_are_tidied_inside_submenus_too() {
    let mut node = tree(vec![tree(vec![sep(), labelled("Deep"), sep()])]);
    tidy(&mut node);
    assert_eq!(node.children[0].children.len(), 1);
    assert_eq!(node.children[0].children[0].label, "Deep");
}

#[test]
fn a_mnemonic_underscore_is_removed_but_a_doubled_one_survives() {
    assert_eq!(strip_mnemonics("_Quit"), "Quit");
    assert_eq!(strip_mnemonics("E_xit"), "Exit");
    assert_eq!(strip_mnemonics("Wi__Fi"), "Wi_Fi");
    assert_eq!(strip_mnemonics("no mnemonic"), "no mnemonic");
    assert_eq!(strip_mnemonics(""), "");
}

#[test]
fn a_trailing_underscore_does_not_panic() {
    assert_eq!(strip_mnemonics("Quit_"), "Quit");
}

#[test]
fn defaults_apply_when_an_application_sends_no_properties() {
    let node = node_from_parts(7, &props(&[]), Vec::new());
    assert_eq!(node.id, 7);
    assert!(node.enabled, "items default to enabled per the spec");
    assert!(!node.separator);
    assert!(node.toggle.is_none());
    assert!(!node.submenu);
}

#[test]
fn a_separator_is_recognised() {
    let node = node_from_parts(1, &props(&[("type", Value::from("separator"))]), Vec::new());
    assert!(node.separator);
}

#[test]
fn a_disabled_item_is_recognised() {
    let node = node_from_parts(1, &props(&[("enabled", Value::from(false))]), Vec::new());
    assert!(!node.enabled);
}

#[test]
fn checkmarks_and_radios_carry_their_state() {
    let checked = node_from_parts(
        1,
        &props(&[
            ("toggle-type", Value::from("checkmark")),
            ("toggle-state", Value::from(1i32)),
        ]),
        Vec::new(),
    );
    assert_eq!(checked.toggle, Some(DbusToggle::Checkmark(true)));

    let radio = node_from_parts(
        2,
        &props(&[
            ("toggle-type", Value::from("radio")),
            ("toggle-state", Value::from(0i32)),
        ]),
        Vec::new(),
    );
    assert_eq!(radio.toggle, Some(DbusToggle::Radio(false)));
}

#[test]
fn an_indeterminate_toggle_reads_as_unchecked() {
    let node = node_from_parts(
        1,
        &props(&[
            ("toggle-type", Value::from("checkmark")),
            ("toggle-state", Value::from(-1i32)),
        ]),
        Vec::new(),
    );
    assert_eq!(node.toggle, Some(DbusToggle::Checkmark(false)));
}

#[test]
fn a_label_is_stripped_of_mnemonics_and_sanitized() {
    let node = node_from_parts(
        1,
        &props(&[("label", Value::from("_Open\nSettings"))]),
        Vec::new(),
    );
    assert_eq!(node.label, "Open Settings");
}

#[test]
fn having_children_implies_a_submenu_even_without_the_property() {
    let child = node_from_parts(2, &props(&[]), Vec::new());
    let parent = node_from_parts(1, &props(&[]), vec![child]);
    assert!(parent.submenu);
    assert_eq!(parent.children.len(), 1);
}

#[test]
fn children_display_marks_a_submenu_that_has_not_been_fetched_yet() {
    let node = node_from_parts(
        1,
        &props(&[("children-display", Value::from("submenu"))]),
        Vec::new(),
    );
    assert!(node.submenu, "the arrow must show before the children arrive");
}
