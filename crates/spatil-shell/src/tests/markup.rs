use super::*;

fn span(text: &str, bold: bool) -> Span {
    Span { text: text.to_string(), bold, italic: false }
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
    assert!(fitted.last().unwrap().text.ends_with('…'));
    let short = [span("short\nbody", false)];
    assert_eq!(fit_body(&short, font), vec![span("short body", false)]);
}
