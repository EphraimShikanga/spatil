use super::*;

#[test]
fn the_confirmation_is_as_tall_as_the_design() {
    assert!((confirm_height(3) - 144.02).abs() < 0.01, "the block with three lines of body");
}

#[test]
fn a_confirmation_without_a_body_drops_its_gap() {
    assert!((confirm_height(0) - 84.0).abs() < 0.01);
}

#[test]
fn glyphs_follow_the_answers() {
    assert!(glyph(SessionAction::ShutDown, true).1.is_empty(), "the confirmation's own glyph");
    assert!(glyph(SessionAction::ShutDown, false).1.contains(&Swap::Ink(Tone::Text, Tone::Soft)));
    assert!(glyph(SessionAction::LogOut, true).1.contains(&Swap::Ink(Tone::Soft, Tone::Text)));
}
