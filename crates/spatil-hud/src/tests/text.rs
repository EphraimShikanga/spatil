use super::*;

const FONT: &str = "sans-serif";
const SIZE: f32 = 13.0;

#[test]
fn line_boxes_sit_where_chrome_measured_them() {
    ensure_fonts();
    if !fonts_available() {
        return;
    }
    // (size, weight, line-height, text top minus line top) as the browser lays them out.
    for (size, weight, lh, want) in [
        (12.0, 400, 16.8, -1.0),
        (13.0, 400, 19.5, 0.0),
        (12.5, 400, 21.25, 2.0),
        (12.5, 400, 20.0, 1.0),
        (11.5, 400, 14.95, -1.0),
        (11.5, 400, 17.25, 1.0),
        (11.5, 400, 16.675, 0.0),
    ] {
        assert_eq!(line_box_offset("Noto Sans", size, weight, lh), want, "{size}/{lh}");
    }
}

#[test]
fn tracked_text_measures_like_chrome() {
    ensure_fonts();
    if !fonts_available() {
        return;
    }
    let noto = "Noto Sans";
    let cases = [
        ("RUNNING IN BACKGROUND", 11.0, 500, 0.6, 159.48),
        ("14:32", 28.0, 300, 0.5, 73.3),
        ("Friday 27 November", 12.5, 400, 0.0, 118.56),
        ("Keep awake", 11.0, 400, 0.0, 61.92),
        ("72% · 4h 10m", 11.5, 400, 0.0, 72.36),
    ];
    for (text, size, weight, tracking, chrome) in cases {
        let w = measure_tracked(text, noto, size, weight, tracking);
        assert!((w - chrome).abs() < 0.6, "{text:?}: {w:.2} vs Chrome {chrome}");
    }
    let (h, base) = css_box(noto, 13.0, 400);
    assert_eq!((h, base), (18.0, 14.0), "Chrome's 13px text box");
}

#[test]
fn a_missing_weight_falls_back_the_way_css_does() {
    let noto = [100, 300, 400, 500, 700, 900];
    assert_eq!(nearest_weight(&noto, 600), 700, "semibold without a semibold face is bold");
    assert_eq!(nearest_weight(&noto, 500), 500);
    assert_eq!(nearest_weight(&[300, 400, 700], 500), 400, "500 looks lighter before heavier");
    assert_eq!(nearest_weight(&[100, 700], 200), 100);
    assert_eq!(nearest_weight(&[], 600), 600);
}


#[test]
fn measure_empty_is_zero_without_touching_fonts() {
    assert_eq!(measure("", FONT, SIZE, REGULAR), 0.0);
}

#[test]
fn measure_grows_with_text_length() {
    ensure_fonts();
    if !fonts_available() {
        return;
    }
    let short = measure("i", FONT, SIZE, REGULAR);
    let long = measure("iiiiiiiiii", FONT, SIZE, REGULAR);
    assert!(short > 0.0);
    assert!(long > short);
}

#[test]
fn fit_returns_the_whole_string_when_it_fits() {
    ensure_fonts();
    if !fonts_available() {
        return;
    }
    let (text, width) = fit("Wi-Fi", FONT, SIZE, REGULAR, 10_000.0);
    assert_eq!(text, "Wi-Fi");
    assert!(width > 0.0);
}

#[test]
fn fit_ellipsizes_and_respects_the_budget() {
    ensure_fonts();
    if !fonts_available() {
        return;
    }
    let long = "A network name far too long for the arc to show in full";
    let budget = measure(long, FONT, SIZE, REGULAR) / 2.0;
    let (text, width) = fit(long, FONT, SIZE, REGULAR, budget);
    assert!(text.ends_with(ELLIPSIS));
    assert!(text.chars().count() < long.chars().count());
    assert!(width <= budget);
}

#[test]
fn fit_yields_nothing_when_even_an_ellipsis_overflows() {
    ensure_fonts();
    if !fonts_available() {
        return;
    }
    assert_eq!(fit("Battery", FONT, SIZE, REGULAR, 0.5), (String::new(), 0.0));
}

#[test]
fn shape_places_one_glyph_per_character_left_to_right() {
    ensure_fonts();
    if !fonts_available() {
        return;
    }
    let shaped = shape("abc", FONT, SIZE, REGULAR);
    assert_eq!(shaped.glyphs.len(), 3);
    assert!(shaped.width > 0.0);
    assert!(shaped.ascent > 0.0);
    let xs: Vec<i32> = shaped.glyphs.iter().map(|g| g.x).collect();
    assert!(xs.windows(2).all(|w| w[0] <= w[1]), "{xs:?}");
}

#[test]
fn shaped_glyphs_rasterize_to_straight_alpha_rgba() {
    ensure_fonts();
    if !fonts_available() {
        return;
    }
    let shaped = shape("H", FONT, SIZE, REGULAR);
    let glyph = shaped.glyphs.first().expect("one glyph");
    let Some(image) = rasterize(glyph.key) else {
        return;
    };
    assert_eq!(image.rgba.len(), (image.width * image.height * 4) as usize);
    assert!(image.rgba.chunks(4).any(|px| px[3] > 0));
}

#[test]
fn everything_degrades_to_empty_without_a_font_system() {
    assert_eq!(measure("", FONT, SIZE, REGULAR), 0.0);
    assert!(shape("", FONT, SIZE, REGULAR).glyphs.is_empty());
}
