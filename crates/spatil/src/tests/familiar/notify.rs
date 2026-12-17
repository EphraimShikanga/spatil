use super::*;

fn span(text: &str, bold: bool) -> Span {
    Span { text: text.to_string(), bold, italic: false }
}

#[test]
fn claim_follows_the_backend_the_flag_and_the_own_shell_setting() {
    assert!(wants_claim(false, false, true), "DRM claims");
    assert!(!wants_claim(true, false, true), "nested only watches");
    assert!(wants_claim(true, true, true), "nested with --own-notifications claims");
    assert!(!wants_claim(false, true, false), "never under 'Use my own shell instead'");
}

#[test]
fn truncation_keeps_runs_and_ends_in_an_ellipsis() {
    let spans = [span("Hello ", false), span("bold", true), span(" world", false)];
    assert_eq!(truncate(&spans, 8), vec![span("Hello ", false), span("bo…", true)]);
    assert_eq!(truncate(&spans, 6), vec![span("Hello…", false)], "no dangling space before the ellipsis");
    assert_eq!(truncate(&spans, 0), Vec::<Span>::new());
}

#[test]
fn a_long_body_fits_two_lines() {
    spatil_hud::text::ensure_fonts();
    if !spatil_hud::text::fonts_available() {
        return;
    }
    let font = "Noto Sans";
    let long = [span(&"word ".repeat(80), false), span("end", true)];
    let fitted = fit_body(&long, font);
    assert!(lines(&fitted, font) <= BODY_LINES);
    assert!(notify_model::plain(&fitted).ends_with('…'));
    let short = [span("short\nbody", false)];
    assert_eq!(fit_body(&short, font), vec![span("short body", false)]);
}

#[test]
fn midnight_is_counted_from_local_time() {
    let stamp = Stamp { unix_ms: 59_000, date: (2026, 11, 29), hour: 23, minute: 59 };
    assert_eq!(until_midnight(&stamp), Duration::from_secs(2));
}
