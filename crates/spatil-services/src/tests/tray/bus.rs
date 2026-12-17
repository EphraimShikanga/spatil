use super::*;

#[test]
fn a_bare_path_registration_falls_back_to_the_sender() {
    assert_eq!(
        split_service("/StatusNotifierItem", Some(":1.42")),
        Some((":1.42".to_string(), "/StatusNotifierItem".to_string())),
    );
    assert_eq!(split_service("/StatusNotifierItem", None), None);
}

#[test]
fn a_bus_name_registration_uses_the_conventional_path() {
    assert_eq!(
        split_service("org.kde.StatusNotifierItem-1-1", None),
        Some((
            "org.kde.StatusNotifierItem-1-1".to_string(),
            "/StatusNotifierItem".to_string(),
        )),
    );
}

#[test]
fn a_combined_registration_splits_at_the_path() {
    assert_eq!(
        split_service("org.example.Tray/Custom/Path", None),
        Some((
            "org.example.Tray".to_string(),
            "/Custom/Path".to_string(),
        )),
    );
}

#[test]
fn pixmaps_are_byte_swapped_into_texture_order() {
    assert_eq!(argb_be_to_bgra(vec![0xFF, 0xFF, 0x00, 0x00]), vec![
        0x00, 0x00, 0xFF, 0xFF
    ]);
}

#[test]
fn the_largest_sensible_pixmap_wins() {
    let px = |w: i32, h: i32| (w, h, vec![0u8; (w * h * 4) as usize]);
    let best = best_pixmap(vec![px(16, 16), px(64, 64), px(22, 22)]).expect("a pixmap");
    assert_eq!((best.width, best.height), (64, 64));
}

#[test]
fn a_tooltip_joins_its_title_and_description() {
    let raw = |t: &str, d: &str| {
        Some((String::new(), Vec::new(), t.to_string(), d.to_string()))
    };
    assert_eq!(tooltip_text(raw("Network", "Connected to Wi-Fi")), "Network — Connected to Wi-Fi");
    assert_eq!(tooltip_text(raw("Network", "")), "Network");
    assert_eq!(tooltip_text(raw("", "Connected")), "Connected");
    assert_eq!(tooltip_text(raw("Same", "Same")), "Same");
    assert_eq!(tooltip_text(raw("  ", "  ")), "");
}

#[test]
fn an_item_with_no_tooltip_property_yields_an_empty_string() {
    assert_eq!(tooltip_text(None), "");
}

#[test]
fn an_oversized_pixmap_is_still_better_than_none() {
    let px = |w: i32, h: i32| (w, h, vec![0u8; (w * h * 4) as usize]);
    let best = best_pixmap(vec![px(512, 512)]).expect("a pixmap");
    assert_eq!((best.width, best.height), (512, 512));
}

#[test]
fn a_truncated_pixmap_is_rejected_rather_than_read_past_its_end() {
    assert!(best_pixmap(vec![(64, 64, vec![0u8; 16])]).is_none());
    assert!(best_pixmap(vec![(0, 0, Vec::new())]).is_none());
}
