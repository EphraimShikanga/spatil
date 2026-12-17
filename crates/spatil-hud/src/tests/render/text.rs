use super::*;

fn atlas() -> GlyphAtlas {
    GlyphAtlas::new()
}

#[test]
fn boxes_pack_left_to_right_along_one_shelf() {
    let mut a = atlas();
    let first = a.allocate(10, 20).expect("first fits");
    let second = a.allocate(10, 20).expect("second fits");
    assert_eq!(first, (0, 0));
    assert_eq!(second.1, 0, "same shelf");
    assert!(second.0 > first.0, "advanced rightwards");
}

#[test]
fn a_full_row_opens_a_new_shelf_below() {
    let mut a = atlas();
    let first = a.allocate(ATLAS_SIZE - 1, 20).expect("fills the row");
    let second = a.allocate(ATLAS_SIZE - 1, 20).expect("next shelf");
    assert_eq!(first.1, 0);
    assert!(second.1 >= 20, "dropped below the first shelf");
}

#[test]
fn a_short_box_does_not_waste_a_tall_shelf() {
    let mut a = atlas();
    a.allocate(10, 100).expect("tall shelf");
    let short = a.allocate(10, 4).expect("short box");
    assert_ne!(short.1, 0, "opened its own shelf rather than reusing the tall one");
}

#[test]
fn allocation_fails_once_the_atlas_is_exhausted() {
    let mut a = atlas();
    while a.allocate(ATLAS_SIZE - 1, 64).is_some() {}
    assert!(a.allocate(ATLAS_SIZE - 1, 64).is_none());
}

#[test]
fn a_box_larger_than_the_atlas_is_refused_outright() {
    let mut a = atlas();
    assert!(a.allocate(ATLAS_SIZE + 1, 10).is_none());
    assert!(a.allocate(10, ATLAS_SIZE + 1).is_none());
}

#[test]
fn clearing_returns_the_whole_atlas() {
    let mut a = atlas();
    while a.allocate(ATLAS_SIZE - 1, 64).is_some() {}
    a.clear();
    assert_eq!(a.allocate(10, 20), Some((0, 0)));
    assert_eq!(a.len(), 0);
}

#[test]
fn padding_keeps_neighbours_from_touching() {
    let mut a = atlas();
    let first = a.allocate(10, 20).expect("first");
    let second = a.allocate(10, 20).expect("second");
    assert!(
        second.0 >= first.0 + 10 + GLYPH_PAD,
        "adjacent glyphs would bleed under linear filtering"
    );
}
