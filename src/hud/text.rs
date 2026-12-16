use std::cell::RefCell;
use std::sync::{Mutex, OnceLock};

use cosmic_text::{
    Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight,
    Wrap,
};

pub const MAX_LABEL_CHARS: usize = 256;
const ELLIPSIS: char = '…';
const LINE_HEIGHT: f32 = 1.25;
pub const REGULAR: u16 = 400;
/// OR-ed into a weight to shape italic; CSS weights are multiples of 100, so the low bit is free.
pub const ITALIC: u16 = 1;

static FONT_SYSTEM: OnceLock<Mutex<FontSystem>> = OnceLock::new();

thread_local! {
    static SWASH_CACHE: RefCell<SwashCache> = RefCell::new(SwashCache::new());
}

#[derive(Debug, Clone, Copy)]
pub struct PlacedGlyph {
    pub key: CacheKey,
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Default)]
pub struct ShapedText {
    pub glyphs: Vec<PlacedGlyph>,
    pub width: f32,
    pub ascent: f32,
}

pub struct GlyphImage {
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
    pub color: bool,
    pub rgba: Vec<u8>,
}

/// Starts the system font scan on a background thread. Idempotent.
pub fn warm_fonts(on_loaded: impl FnOnce() + Send + 'static) {
    if FONT_SYSTEM.get().is_some() {
        on_loaded();
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("spatil-font-warm".into())
        .spawn(move || {
            let _ = FONT_SYSTEM.set(Mutex::new(FontSystem::new()));
            on_loaded();
        });
    if let Err(err) = spawned {
        tracing::warn!("failed to spawn font-warm thread: {err}");
    }
}

pub fn fonts_ready() -> bool {
    FONT_SYSTEM.get().is_some()
}

pub fn fonts_available() -> bool {
    with_font_system(|fs| fs.db().faces().next().is_some()).unwrap_or(false)
}

pub fn line_height(size: f32) -> f32 {
    size * LINE_HEIGHT
}

/// Flattens an externally-supplied string to one printable line of bounded length.
pub fn sanitize(input: &str) -> String {
    sanitize_to(input, MAX_LABEL_CHARS)
}

pub fn sanitize_to(input: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    let mut pending_space = false;
    for ch in input.chars() {
        if count >= max_chars {
            break;
        }
        if ch.is_whitespace() || ch == '\u{2028}' || ch == '\u{2029}' {
            pending_space = !out.is_empty();
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if pending_space {
            out.push(' ');
            count += 1;
            pending_space = false;
            if count >= max_chars {
                break;
            }
        }
        out.push(ch);
        count += 1;
    }
    out
}

pub fn measure(text: &str, font: &str, size: f32, weight: u16) -> f32 {
    measure_tracked(text, font, size, weight, 0.0)
}

/// Width with CSS `letter-spacing` (px), which also follows the last glyph, as in Chrome.
pub fn measure_tracked(text: &str, font: &str, size: f32, weight: u16, tracking: f32) -> f32 {
    if text.is_empty() || !fonts_available() {
        return 0.0;
    }
    with_font_system(|fs| {
        shape_line_tracked(fs, text, font, size, weight, tracking)
            .layout_runs()
            .map(|run| run.line_w)
            .fold(0.0_f32, f32::max)
    })
    .unwrap_or(0.0)
}

/// Tail-truncates with an ellipsis to fit `max_width`; empty when not even that fits.
pub fn fit(text: &str, font: &str, size: f32, weight: u16, max_width: f32) -> (String, f32) {
    if !fonts_available() {
        return (String::new(), 0.0);
    }
    let full = measure(text, font, size, weight);
    if full <= max_width {
        return (text.to_string(), full);
    }
    let ellipsis = ELLIPSIS.to_string();
    if measure(&ellipsis, font, size, weight) > max_width {
        return (String::new(), 0.0);
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        let candidate: String = chars[..mid].iter().collect::<String>() + &ellipsis;
        if measure(&candidate, font, size, weight) <= max_width {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let fitted: String = chars[..lo].iter().collect::<String>() + &ellipsis;
    let width = measure(&fitted, font, size, weight);
    (fitted, width)
}

/// The font's ascent and descent at `size`, as fractions read from the face regular text uses.
pub fn metrics(font: &str, size: f32, weight: u16) -> (f32, f32) {
    static CACHE: OnceLock<Mutex<std::collections::HashMap<(String, u16), (f32, f32)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = (font.to_string(), weight);
    if let Some(&(a, d)) = cache.lock().ok().and_then(|c| c.get(&key).copied()).as_ref() {
        return (a * size, d * size);
    }
    let probe = 100.0;
    let found = with_font_system(|fs| {
        let mut buffer = shape_line(fs, "Ag", font, probe, weight);
        buffer
            .line_layout(fs, 0)
            .and_then(|lines| lines.first())
            .map(|line| (line.max_ascent / probe, line.max_descent / probe))
    })
    .flatten();
    let (a, d) = found.unwrap_or((1.069, 0.293));
    if found.is_some()
        && let Ok(mut c) = cache.lock()
    {
        c.insert(key, (a, d));
    }
    (a * size, d * size)
}

/// Chrome's text box for one line at `size`: its height, and the baseline's offset from its top.
pub fn css_box(font: &str, size: f32, weight: u16) -> (f32, f32) {
    let (a, d) = metrics(font, size, weight);
    (a.round() + d.round(), a.round())
}

/// The face's underline below the baseline and its thickness at `size`, as Chrome draws a
/// text-decoration: thickness rounded to whole pixels (at least one).
pub fn underline(font: &str, size: f32, weight: u16) -> (f32, f32) {
    let found = with_font_system(|fs| {
        let mut buffer = shape_line(fs, "A", font, 100.0, weight);
        let id = buffer.layout_runs().next()?.glyphs.first()?.font_id;
        let _ = &mut buffer;
        let face = fs.get_font(id, Weight(weight))?;
        let m = face.as_swash().metrics(&[]);
        let upem = m.units_per_em as f32;
        Some((-m.underline_offset / upem, m.stroke_size / upem))
    })
    .flatten();
    let (offset, thickness) = found.unwrap_or((0.1, 0.05));
    ((offset * size).max(1.0), (thickness * size).round().max(1.0))
}

/// Where Chrome puts a line's text box inside a line of `line_height`: the half-leading,
/// floored to a whole pixel (the spec's measured boxes all agree with this).
pub fn line_box_offset(font: &str, size: f32, weight: u16, line_height: f32) -> f32 {
    let (h, _) = css_box(font, size, weight);
    ((line_height - h) * 0.5).floor()
}

/// Greedy word wrap to `max_width`; the last of `max_lines` is ellipsised if text remains.
pub fn wrap(text: &str, font: &str, size: f32, weight: u16, max_width: f32, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut words = text.split(' ').filter(|w| !w.is_empty()).peekable();
    while let Some(word) = words.next() {
        let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if line.is_empty() || measure(&candidate, font, size, weight) <= max_width {
            line = candidate;
            continue;
        }
        if lines.len() + 1 == max_lines {
            let rest: Vec<&str> = std::iter::once(word).chain(words).collect();
            let (last, _) = fit(&format!("{line} {}", rest.join(" ")), font, size, weight, max_width);
            lines.push(last);
            return lines;
        }
        lines.push(std::mem::replace(&mut line, word.to_string()));
    }
    if !line.is_empty() {
        let (last, _) = fit(&line, font, size, weight, max_width);
        lines.push(last);
    }
    lines
}

/// The longest tail of `text` that fits `max_width`, so the newest words stay visible.
pub fn fit_tail(text: &str, font: &str, size: f32, weight: u16, max_width: f32) -> (String, f32) {
    let full = measure(text, font, size, weight);
    if full <= max_width {
        return (text.to_string(), full);
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        let candidate: String = chars[chars.len() - mid..].iter().collect();
        if measure(&candidate, font, size, weight) <= max_width {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let tail: String = chars[chars.len() - lo..].iter().collect();
    let width = measure(&tail, font, size, weight);
    (tail, width)
}

/// Glyph positions relative to a pen at the origin, baseline at `ascent`.
pub fn shape(text: &str, font: &str, size: f32, weight: u16) -> ShapedText {
    shape_tracked(text, font, size, weight, 0.0)
}

pub fn shape_tracked(text: &str, font: &str, size: f32, weight: u16, tracking: f32) -> ShapedText {
    if text.is_empty() || !fonts_available() {
        return ShapedText::default();
    }
    with_font_system(|fs| {
        let mut buffer = shape_line_tracked(fs, text, font, size, weight, tracking);
        let (ascent, _descent) = buffer
            .line_layout(fs, 0)
            .and_then(|lines| lines.first())
            .map(|line| (line.max_ascent, line.max_descent))
            .unwrap_or((size * 0.8, size * 0.2));
        let mut glyphs = Vec::new();
        let mut width = 0.0_f32;
        for run in buffer.layout_runs() {
            width = width.max(run.line_w);
            for glyph in run.glyphs {
                let physical = glyph.physical((0.0, 0.0), 1.0);
                glyphs.push(PlacedGlyph {
                    key: physical.cache_key,
                    x: physical.x,
                    y: physical.y,
                });
            }
        }
        ShapedText {
            glyphs,
            width,
            ascent,
        }
    })
    .unwrap_or_default()
}

/// Rasterizes one glyph to straight-alpha RGBA. `color` marks an emoji bitmap.
pub fn rasterize(key: CacheKey) -> Option<GlyphImage> {
    with_font_system(|fs| {
        SWASH_CACHE.with_borrow_mut(|cache| {
            let image = cache.get_image_uncached(fs, key)?;
            let (w, h) = (image.placement.width, image.placement.height);
            if w == 0 || h == 0 {
                return None;
            }
            let pixels = (w * h) as usize;
            let mut rgba = vec![0u8; pixels * 4];
            match image.content {
                SwashContent::Mask => {
                    if image.data.len() < pixels {
                        return None;
                    }
                    for i in 0..pixels {
                        rgba[i * 4] = 255;
                        rgba[i * 4 + 1] = 255;
                        rgba[i * 4 + 2] = 255;
                        rgba[i * 4 + 3] = image.data[i];
                    }
                }
                SwashContent::Color => {
                    if image.data.len() < pixels * 4 {
                        return None;
                    }
                    rgba.copy_from_slice(&image.data[..pixels * 4]);
                }
                SwashContent::SubpixelMask => {
                    if image.data.len() < pixels * 4 {
                        return None;
                    }
                    for i in 0..pixels {
                        let rgb = &image.data[i * 4..i * 4 + 3];
                        let coverage =
                            ((rgb[0] as u16 + rgb[1] as u16 + rgb[2] as u16) / 3) as u8;
                        rgba[i * 4] = 255;
                        rgba[i * 4 + 1] = 255;
                        rgba[i * 4 + 2] = 255;
                        rgba[i * 4 + 3] = coverage;
                    }
                }
            }
            Some(GlyphImage {
                width: w,
                height: h,
                left: image.placement.left,
                top: image.placement.top,
                color: matches!(image.content, SwashContent::Color),
                rgba,
            })
        })
    })
    .flatten()
}

pub fn probe(font: &str, size: f32) {
    let started = std::time::Instant::now();
    let _ = FONT_SYSTEM.set(Mutex::new(FontSystem::new()));
    let scan = started.elapsed();
    let faces = with_font_system(|fs| fs.db().len()).unwrap_or(0);
    println!("font scan: {scan:?} for {faces} faces");
    if !fonts_available() {
        println!("no fonts installed; every text surface will render empty");
        return;
    }

    for sample in [
        "WiFi (70%)",
        "Battery 63% (charging)",
        "日本語のテキスト",
        "العربية",
        "emoji 🔋📶",
    ] {
        let shaped = shape(sample, font, size, REGULAR);
        let colored = shaped
            .glyphs
            .iter()
            .filter(|g| rasterize(g.key).is_some_and(|i| i.color))
            .count();
        println!(
            "{sample:>24} -> {:>3} glyphs, {:>6.1}px wide, ascent {:.1}, {colored} colour",
            shaped.glyphs.len(),
            shaped.width,
            shaped.ascent,
        );
    }

    let long = "A network name far too long to fit on the arc beside the orb";
    let budget = measure(long, font, size, REGULAR) / 3.0;
    let (fitted, width) = fit(long, font, size, REGULAR, budget);
    println!("ellipsised to {width:.1}px (budget {budget:.1}): {fitted:?}");
}

fn with_font_system<R>(f: impl FnOnce(&mut FontSystem) -> R) -> Option<R> {
    let mut fs = FONT_SYSTEM.get()?.lock().ok()?;
    Some(f(&mut fs))
}

fn family_of(name: &str) -> Family<'_> {
    match name {
        "monospace" => Family::Monospace,
        "sans-serif" | "" => Family::SansSerif,
        "serif" => Family::Serif,
        "cursive" => Family::Cursive,
        "fantasy" => Family::Fantasy,
        _ => Family::Name(name),
    }
}

/// CSS font-weight fallback: a family without the asked weight uses its nearest one, heavier
/// first above 500, lighter first below 400, rather than letting fontdb switch family.
pub fn nearest_weight(available: &[u16], wanted: u16) -> u16 {
    if available.is_empty() || available.contains(&wanted) {
        return wanted;
    }
    let mut lighter: Vec<u16> = available.iter().copied().filter(|w| *w < wanted).collect();
    let mut heavier: Vec<u16> = available.iter().copied().filter(|w| *w > wanted).collect();
    lighter.sort_unstable_by(|a, b| b.cmp(a));
    heavier.sort_unstable();
    let pick = if (400..=500).contains(&wanted) {
        heavier.iter().find(|w| **w <= 500).or(lighter.first()).or(heavier.first())
    } else if wanted < 400 {
        lighter.first().or(heavier.first())
    } else {
        heavier.first().or(lighter.first())
    };
    pick.copied().unwrap_or(wanted)
}

/// The family regular Latin text really lands on; a generic name can map to an absent family.
fn landed_family(fs: &mut FontSystem, font: &str) -> String {
    let mut buffer = Buffer::new(fs, Metrics::new(16.0, 20.0));
    let attrs = Attrs::new().family(family_of(font)).weight(Weight(REGULAR));
    buffer.set_text(fs, "Ag", &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(fs, false);
    let id = buffer.layout_runs().flat_map(|run| run.glyphs.iter()).map(|g| g.font_id).next();
    id.and_then(|id| fs.db().face(id))
        .and_then(|face| face.families.first().map(|(name, _)| name.clone()))
        .unwrap_or_else(|| fs.db().family_name(&family_of(font)).to_string())
}

fn resolve_weight(fs: &mut FontSystem, font: &str, wanted: u16) -> u16 {
    static CACHE: OnceLock<Mutex<std::collections::HashMap<(String, u16), u16>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = (font.to_string(), wanted);
    if let Some(hit) = cache.lock().ok().and_then(|c| c.get(&key).copied()) {
        return hit;
    }
    let family = landed_family(fs, font);
    let available: Vec<u16> = fs
        .db()
        .faces()
        .filter(|f| f.style == cosmic_text::Style::Normal)
        .filter(|f| f.families.iter().any(|(name, _)| name.eq_ignore_ascii_case(&family)))
        .map(|f| f.weight.0)
        .collect();
    let resolved = nearest_weight(&available, wanted);
    if let Ok(mut c) = cache.lock() {
        c.insert(key, resolved);
    }
    resolved
}

fn shape_line(fs: &mut FontSystem, text: &str, font: &str, size: f32, weight: u16) -> Buffer {
    shape_line_tracked(fs, text, font, size, weight, 0.0)
}

fn shape_line_tracked(fs: &mut FontSystem, text: &str, font: &str, size: f32, weight: u16, tracking: f32) -> Buffer {
    let size = size.max(1.0);
    let italic = weight & ITALIC != 0;
    let weight = resolve_weight(fs, font, weight & !ITALIC);
    let mut buffer = Buffer::new(fs, Metrics::new(size, line_height(size)));
    buffer.set_wrap(fs, Wrap::None);
    buffer.set_size(fs, None, Some(size * 4.0));
    let mut attrs = Attrs::new().family(family_of(font)).weight(Weight(weight));
    if italic {
        attrs = attrs.style(cosmic_text::Style::Italic);
    }
    if tracking != 0.0 {
        attrs = attrs.letter_spacing(tracking / size);
    }
    buffer.set_text(fs, text, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(fs, false);
    buffer
}

/// Loads the system fonts on this thread, for tests.
#[cfg(test)]
pub fn ensure_fonts() {
    let _ = FONT_SYSTEM.set(Mutex::new(FontSystem::new()));
}

#[cfg(test)]
mod tests {
    use super::*;

    const FONT: &str = "sans-serif";
    const SIZE: f32 = 13.0;

    #[test]
    fn line_boxes_sit_where_chrome_measured_them() {
        ensure_fonts();
        if !fonts_available() {
            return;
        }
        // (size, weight, line-height, text top minus line top) from the stage-3 specs.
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
}
