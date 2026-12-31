use super::*;

const ORB: [f32; 4] = [360.0, 740.0, 56.0, 56.0];

#[test]
fn the_card_lands_where_the_design_puts_it() {
    let card = anchor(Corner::BottomRight, ORB, 509.0);
    assert_eq!(card, [48.0, 299.0, 380.0, 509.0], "the Overview's card");
    let wifi = anchor(Corner::BottomRight, ORB, 579.0);
    assert_eq!(band_rect(Corner::BottomRight, wifi), [64.0, 215.0, 348.0, 80.0], "the Overview's band behind Wi-Fi");
}

#[test]
fn on_top_corners_the_band_peeks_past_the_bottom() {
    let orb = [24.0, 24.0, 56.0, 56.0];
    let card = anchor(Corner::TopLeft, orb, 579.0);
    assert_eq!(card[1], 12.0);
    let band = band_rect(Corner::TopLeft, card);
    assert_eq!(band[1] + band[3], card[1] + card[3] + 14.0);
}

#[test]
fn the_stack_pushes_backs_and_resets() {
    let mut card = CardRuntime::default();
    assert_eq!(card.top(), Panel::Overview);
    assert!(!card.back(), "the root has no level above it");
    card.push(Panel::Wifi);
    card.push(Panel::Wifi);
    assert_eq!(card.depth(), 2, "pushing the open panel again is a no-op");
    card.wifi.expanded = Some("HomeNet-5G".into());
    assert!(card.back());
    assert_eq!(card.top(), Panel::Overview);
    assert!(card.wifi.expanded.is_none(), "going back closes an open row");
    card.push(Panel::Wifi);
    card.reset();
    assert_eq!((card.depth(), card.shown), (1, Panel::Overview), "closing returns to the overview");
}
