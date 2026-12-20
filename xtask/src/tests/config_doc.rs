use super::*;

const SAMPLE: &str = r##"# The intro.

# Lead for include.
# include = ["a.toml"]

# About the section.
#   a preformatted line
[thing]
# Above the key.
colour = "#123456"   # the colour
size = 3             # first half of a sentence,
grow = true          #   the second half.
                     # And a continuation.
# maybe = 1.5        # optional
list = [
  # "commented",
  "kept",
]

# Aids.
# [debug]
# devices = []

# Bindings.
[keybindings]
"Super+q" = "close_window"
# A lead.
# "Super+h" = "minimize"
"Super+Prior" = "tilt up"  # Page Up
"##;

#[test]
fn reads_sections_keys_and_prose() {
    let doc = parse(SAMPLE).unwrap();
    assert_eq!(doc.intro, vec![Block::Para("The intro.".into())]);

    let top = &doc.sections[0];
    assert_eq!(top.keys[0].name, "include");
    assert!(top.keys[0].optional);
    assert_eq!(top.keys[0].description, vec![Block::Para("Lead for include.".into())]);

    let thing = &doc.sections[1];
    assert_eq!(thing.name, "thing");
    assert_eq!(
        thing.description,
        vec![Block::Para("About the section.".into()), Block::Pre("a preformatted line".into())]
    );
    let names: Vec<&str> = thing.keys.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(names, ["colour", "size", "grow", "maybe", "list"]);
    assert_eq!(thing.keys[0].value, "\"#123456\"");
    assert_eq!(thing.keys[0].kind, "string");
    assert_eq!(thing.keys[0].summary, "the colour");
    assert_eq!(thing.keys[0].description, vec![Block::Para("Above the key.".into())]);
    let joined = "first half of a sentence, the second half. And a continuation.";
    assert_eq!(thing.keys[1].summary, joined);
    assert_eq!(thing.keys[2].summary, joined);
    assert!(thing.keys[3].optional);
    assert_eq!(thing.keys[3].kind, "float");
    assert_eq!(thing.keys[4].kind, "array");
    assert!(thing.keys[4].value.contains("\"kept\""));

    let debug = &doc.sections[2];
    assert!(debug.commented);
    assert_eq!(debug.description, vec![Block::Para("Aids.".into())]);
    assert_eq!(debug.keys[0].name, "devices");

    let keys = &doc.sections[3];
    assert_eq!(keys.bindings.len(), 3);
    assert!(keys.bindings[1].commented);
    assert_eq!(keys.bindings[1].lead, vec![Block::Para("A lead.".into())]);
    assert_eq!(keys.bindings[2].note, "Page Up");
}

#[test]
fn prose_with_an_equals_sign_is_not_a_key() {
    let doc = parse("[s]\n# Set familiar_enabled = false to use your own.\n# flag = false to hand it over\nx = 1\n").unwrap();
    assert_eq!(doc.sections[1].keys.len(), 1);
    assert_eq!(doc.sections[1].keys[0].name, "x");
}

#[test]
fn hashes_inside_strings_are_not_comments() {
    assert_eq!(split_inline(r##"c = "#fff" # white"##), ("c = \"#fff\"", Some("white".into())));
    assert_eq!(split_inline(r#"c = 'a#b'"#), ("c = 'a#b'", None));
}

#[test]
fn an_array_of_tables_is_a_section_marked_array() {
    let doc = parse("# One per screen.\n# [[output]]\n# match = \"DP-1\"  # the connector\n\n[[thing]]\nsize = 3\n").unwrap();
    let output = doc.sections.iter().find(|s| s.name == "output").unwrap();
    assert!(output.array && output.commented);
    assert_eq!(output.keys[0].name, "match");
    let thing = doc.sections.iter().find(|s| s.name == "thing").unwrap();
    assert!(thing.array && !thing.commented);
    assert_eq!(thing.keys[0].name, "size");
}
