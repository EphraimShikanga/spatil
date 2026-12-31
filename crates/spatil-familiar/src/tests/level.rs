use super::*;

#[test]
fn the_marks_fill_clockwise_from_one_and_twelve_is_full() {
    let m = level_marks(0.62);
    // The design's 0.62: 0.62 × 12 = 7.44, so one to seven are lit and eight is 44% lit.
    for i in 1..=7 {
        assert_eq!(m[i], 1.0, "mark {i}");
    }
    assert!((m[8] - 0.44).abs() < 1e-4, "{}", m[8]);
    assert_eq!(m[9], 0.0);
    assert_eq!(m[0], 0.0, "twelve o'clock is the last");
    let b = level_marks(0.40);
    assert_eq!(&b[1..5], &[1.0; 4]);
    assert!((b[5] - 0.8).abs() < 1e-4);
    assert_eq!(level_marks(1.0), [1.0; MARKS]);
    assert_eq!(level_marks(0.0), [0.0; MARKS]);
}

const ORB: [f32; 4] = [360.0, 116.0, 56.0, 56.0];

#[test]
fn the_closed_strip_is_the_spec_rect() {
    let g = geometry(Corner::BottomRight, ORB, None);
    assert_eq!(g.strip, [160.0, 122.0, 228.0, 44.0], "the design's strip");
    assert_eq!(g.content, [176.0, 352.0], "its content box");
    assert_eq!(g.strip_at(0.5)[0] + g.strip_at(0.5)[2], g.anchor, "it grows away from the orb");
}

#[test]
fn a_left_orb_grows_its_strip_right_with_the_insets_swapped() {
    let g = geometry(Corner::BottomLeft, [24.0, 116.0, 56.0, 56.0], None);
    assert_eq!(g.strip, [52.0, 122.0, 228.0, 44.0]);
    assert_eq!(g.content, [52.0 + 36.0, 280.0 - 16.0]);
    assert!(!g.grows_left);
}

#[test]
fn with_the_card_open_the_strip_covers_the_foot() {
    let card = [48.0, 1250.0, 380.0, 200.0];
    let g = geometry(Corner::BottomRight, [360.0, 1382.0, 56.0, 56.0], Some(card));
    assert_eq!(g.strip, [60.0, 1388.0, 306.0, 44.0], "the design's strip over the foot");
    assert_eq!(g.content, [74.0, 342.0], "its content box");
}

#[test]
fn the_value_text_follows_the_kind() {
    assert_eq!(volume_content(0.62, false, "x").value.text(), "62%");
    assert_eq!(volume_content(0.62, true, "x").value.text(), "Muted");
    assert_eq!(volume_content(0.62, true, "x").icon, "level-muted");
    assert_eq!([0.0, 0.004, 0.01, 0.5, 0.51, 1.0].map(|level| speaker(level, false)), ["volume-none", "volume-none", "volume", "volume", "volume-full", "volume-full"]);
    assert_eq!(brightness_content(0.4, "x").value.text(), "40%");
    assert_eq!(mic_content(true, "x").title, "Microphone off");
    assert_eq!(mic_content(false, "x").icon, "mic");
    assert_eq!(mic_content(true, "x").dial, None);
    assert_eq!(layout_content("French (AZERTY)", "FR").value.text(), "FR");
    assert_eq!(percent(0.625), 63);
}

#[test]
fn layout_codes_are_short_and_uppercase() {
    assert_eq!(layout_code("us,fr", 1, "French"), "FR");
    assert_eq!(layout_code("us", 0, "English (US)"), "US");
    assert_eq!(layout_code(" de , latam", 1, "Spanish (Latin American)"), "LAT");
    assert_eq!(layout_code("us,fr", 0, "English (Dvorak)"), "US");
    assert_eq!(layout_code("", 0, "English (US)"), "ENG");
    assert_eq!(layout_code("us", 3, "Arabic"), "ARA");
    assert_eq!(layout_code("", 0, ""), "");
}

#[test]
fn the_timer_shows_updates_swaps_and_hides() {
    let mut t = LevelTimer::default();
    assert_eq!(t.show(LevelKind::Volume), Show::First);
    t.tick(1000.0);
    assert_eq!(t.show(LevelKind::Volume), Show::Update, "a repeat updates in place");
    t.tick(1400.0);
    assert_eq!(t.kind(), Some(LevelKind::Volume), "the repeat restarted the hold");
    assert_eq!(t.show(LevelKind::Brightness), Show::Swap, "another kind swaps in place");
    t.tick(LEVEL_HOLD_MS - 1.0);
    assert_eq!(t.kind(), Some(LevelKind::Brightness));
    t.tick(1.0);
    assert_eq!(t.kind(), None, "hidden 1.5s after the last change");
    assert_eq!(t.show(LevelKind::Mic), Show::First);
}
