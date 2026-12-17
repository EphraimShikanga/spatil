use super::*;

#[test]
fn a_media_key_draws_the_strip_for_its_window() {
    let now = std::time::Instant::now();
    assert!(!flash_active(None, now));
    let until = now + MEDIA_FLASH;
    assert!(flash_active(Some(until), now + std::time::Duration::from_millis(1499)));
    assert!(!flash_active(Some(until), now + MEDIA_FLASH));
}

const ORB: [f32; 4] = [1844.0, 1004.0, 56.0, 56.0];

#[test]
fn the_crown_is_11_by_16_and_tucks_3px_under_the_rim() {
    let g = geometry(Corner::BottomRight, ORB, None);
    assert_eq!((g.crown[2], g.crown[3]), (11.0, 16.0));
    assert_eq!(g.crown[0] + g.crown[2], ORB[0] + 3.0, "Crown.dc.html: right 77 vs the orb at 80");
    assert_eq!(g.crown[1] + 8.0, ORB[1] + 28.0, "centred on the orb's midline");
}

#[test]
fn the_crown_faces_the_screen_in_every_corner() {
    let left = geometry(Corner::BottomLeft, [20.0, 1004.0, 56.0, 56.0], None);
    assert_eq!(left.crown[0], 20.0 + 56.0 - 3.0, "a left orb wears it on its right");
    assert!(!left.grows_left);
    assert!(geometry(Corner::TopRight, ORB, None).grows_left);
}

#[test]
fn the_closed_strip_runs_304px_from_the_orb_centre() {
    let g = geometry(Corner::BottomRight, ORB, None);
    assert_eq!(g.strip, [ORB[0] + 28.0 - 304.0, ORB[1] + 28.0 - 22.0, 304.0, 44.0]);
    assert_eq!(g.next[0] + BUTTON, ORB[0] + 28.0 - 36.0, "content ends 36px short of the orb end");
    assert_eq!(g.art[0], g.strip[0] + 8.0, "the 260px content box leaves 8px at the far end");
    assert_eq!(g.line[0], g.strip[0] + 22.0);
    assert_eq!(g.strip_at(0.0)[2], 0.0);
    assert_eq!(g.strip_at(0.5)[0] + g.strip_at(0.5)[2], g.anchor, "it grows away from the orb");
}

#[test]
fn content_is_never_mirrored() {
    for corner in [Corner::BottomLeft, Corner::BottomRight] {
        let g = geometry(corner, ORB, None);
        assert!(g.art[0] < g.text[0] && g.text[0] + g.text[1] < g.pause[0] && g.pause[0] < g.next[0]);
    }
}

#[test]
fn with_the_card_open_the_strip_covers_the_foot_up_to_the_orb() {
    let card = [ORB[0] + 68.0 - 340.0, 600.0, 340.0, 472.0];
    let g = geometry(Corner::BottomRight, ORB, Some(card));
    assert_eq!(g.strip[0], card[0] + 12.0);
    assert_eq!(g.strip[0] + g.strip[2], ORB[0] + 6.0);
    assert_eq!(g.art[0], g.strip[0] + 6.0);
}
