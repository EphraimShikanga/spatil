use super::*;

#[test]
fn sanitize_strips_control_characters_and_collapses_whitespace() {
    assert_eq!(sanitize("Wi\u{0000}Fi"), "WiFi");
    assert_eq!(sanitize("a\nb\tc"), "a b c");
    assert_eq!(sanitize("  padded  "), "padded");
    assert_eq!(sanitize(""), "");
}

#[test]
fn sanitize_clamps_length() {
    let long = "x".repeat(MAX_LABEL_CHARS * 4);
    assert_eq!(sanitize(&long).chars().count(), MAX_LABEL_CHARS);
}

#[test]
fn sanitize_keeps_non_latin_text() {
    assert_eq!(sanitize("日本語"), "日本語");
    assert_eq!(sanitize("العربية"), "العربية");
}
