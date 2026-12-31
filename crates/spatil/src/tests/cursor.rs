use super::*;
use spatil_config::Cursor;

fn image(size: u32, delay: u32, tag: u8) -> Image {
    Image {
        size,
        width: size,
        height: size,
        xhot: 1,
        yhot: 2,
        delay,
        pixels_rgba: vec![tag; (size * size * 4) as usize],
        pixels_argb: vec![],
    }
}

fn theme(names: &'static [&'static str]) -> CursorTheme {
    let settings = CursorSettings { theme: "test".into(), size: 24 };
    CursorTheme::with_loader(
        settings,
        Box::new(move |name| names.contains(&name).then(|| vec![image(24, 0, name.len() as u8)])),
    )
}

#[test]
fn settings_prefer_config_then_environment_then_default() {
    let set = Cursor { theme: "Bibata".into(), size: 48, ..Default::default() };
    let unset = Cursor::default();
    assert_eq!(
        CursorSettings::resolve(&set, Some("Adwaita"), Some("32")),
        CursorSettings { theme: "Bibata".into(), size: 48 }
    );
    assert_eq!(
        CursorSettings::resolve(&unset, Some("Adwaita"), Some("32")),
        CursorSettings { theme: "Adwaita".into(), size: 32 }
    );
    assert_eq!(
        CursorSettings::resolve(&unset, None, Some("not a number")),
        CursorSettings { theme: "default".into(), size: 24 }
    );
    assert_eq!(CursorSettings::resolve(&unset, Some("  "), Some("0")).size, 24);
}

#[test]
fn a_name_is_found_directly_or_by_its_alternatives() {
    let mut t = theme(&["text", "default"]);
    assert_eq!(t.get(CursorIcon::Text).0, "text");
    let mut legacy = theme(&["xterm", "left_ptr"]);
    assert_eq!(legacy.get(CursorIcon::Text).0, "xterm", "an alt name");
    assert_eq!(legacy.get(CursorIcon::Default).0, "left_ptr", "default's own alt name");
}

#[test]
fn an_unknown_name_falls_back_to_default_then_the_builtin_arrow() {
    let mut t = theme(&["default"]);
    assert_eq!(t.get(CursorIcon::Wait).0, "default");
    let mut none = theme(&[]);
    let (name, cursor) = none.get(CursorIcon::Wait);
    assert_eq!(name, "builtin");
    assert_eq!(*cursor, XCursor::builtin());
}

#[test]
fn the_frames_nearest_the_size_are_kept() {
    let images = vec![image(24, 10, 1), image(32, 10, 2), image(48, 10, 3), image(32, 10, 4)];
    let cursor = XCursor::from_images(images, 36).unwrap();
    assert_eq!(cursor.frames.len(), 2);
    assert!(cursor.frames.iter().all(|f| f.width == 32));
    assert_eq!(cursor.frames[0].hotspot, (1, 2));
    assert!(XCursor::from_images(vec![], 24).is_none());
}

#[test]
fn animation_follows_each_frames_delay_and_loops() {
    let cursor = XCursor::from_images(vec![image(24, 100, 1), image(24, 50, 2), image(24, 200, 3)], 24).unwrap();
    assert!(cursor.is_animated());
    assert_eq!(cursor.frame_at(0).0, 0);
    assert_eq!(cursor.frame_at(99).0, 0);
    assert_eq!(cursor.frame_at(100).0, 1);
    assert_eq!(cursor.frame_at(149).0, 1);
    assert_eq!(cursor.frame_at(150).0, 2);
    assert_eq!(cursor.frame_at(350).0, 0, "the cycle is 350 ms");
    let still = XCursor::from_images(vec![image(24, 0, 1)], 24).unwrap();
    assert_eq!(still.frame_at(12345).0, 0);
}

fn ctx(client: ClientCursor) -> CursorContext {
    CursorContext {
        flight: false,
        touched: false,
        locked: false,
        travelling: false,
        lock_surface_focused: false,
        spatil: None,
        client_focused: true,
        pointer_locked: false,
        client,
    }
}

#[test]
fn the_client_decides_over_its_own_surface() {
    assert_eq!(choose(ctx(ClientCursor::Hidden)), Choice::Hidden);
    assert_eq!(choose(ctx(ClientCursor::Named(CursorIcon::Text))), Choice::Named(CursorIcon::Text));
    assert_eq!(choose(ctx(ClientCursor::Surface { alive: true })), Choice::ClientSurface);
    assert_eq!(
        choose(ctx(ClientCursor::Surface { alive: false })),
        Choice::Named(CursorIcon::Default),
        "a destroyed cursor surface"
    );
}

#[test]
fn spatil_contexts_override_the_client() {
    let over_hud = CursorContext { spatil: Some(CursorIcon::Default), ..ctx(ClientCursor::Hidden) };
    assert_eq!(choose(over_hud), Choice::Named(CursorIcon::Default));
    let dragging = CursorContext { spatil: Some(CursorIcon::Grabbing), ..ctx(ClientCursor::Named(CursorIcon::Text)) };
    assert_eq!(choose(dragging), Choice::Named(CursorIcon::Grabbing));
    let empty_world = CursorContext { client_focused: false, ..ctx(ClientCursor::Hidden) };
    assert_eq!(choose(empty_world), Choice::Named(CursorIcon::Default));
}

#[test]
fn the_flight_hides_everything() {
    let flying = CursorContext { flight: true, spatil: Some(CursorIcon::Grabbing), ..ctx(ClientCursor::Surface { alive: true }) };
    assert_eq!(choose(flying), Choice::Hidden);
}

#[test]
fn a_touch_hides_the_cursor_until_the_pointer_moves() {
    let touched = CursorContext { touched: true, spatil: Some(CursorIcon::Grabbing), ..ctx(ClientCursor::Named(CursorIcon::Text)) };
    assert_eq!(choose(touched), Choice::Hidden);
    assert_eq!(choose(CursorContext { locked: true, ..touched }), Choice::Hidden);
    assert_eq!(choose(CursorContext { touched: false, ..touched }), Choice::Named(CursorIcon::Grabbing));
}

#[test]
fn travelling_shows_the_dot_over_whatever_the_app_asks_for() {
    let travelling = CursorContext { travelling: true, pointer_locked: true, ..ctx(ClientCursor::Hidden) };
    assert_eq!(choose(travelling), Choice::Dot);
    assert_eq!(choose(CursorContext { locked: true, ..travelling }), Choice::Named(CursorIcon::Default));
}

#[test]
fn the_dot_is_centred_on_its_hotspot() {
    for scale in [1.0, 1.25, 2.0] {
        let dot = XCursor::dot(scale);
        let frame = &dot.frames[0];
        assert_eq!((frame.width as i32, frame.height as i32), (frame.hotspot.0 * 2, frame.hotspot.1 * 2));
        let at = |x: i32, y: i32| &frame.pixels[((y * frame.width as i32 + x) * 4) as usize..][..4];
        assert_eq!(at(frame.hotspot.0, frame.hotspot.1), [255; 4]);
        assert_eq!(at(0, 0), [0; 4]);
    }
}

#[test]
fn locked_only_a_lock_surface_sets_the_cursor() {
    let locked = CursorContext { locked: true, spatil: Some(CursorIcon::Grabbing), ..ctx(ClientCursor::Hidden) };
    assert_eq!(choose(locked), Choice::Named(CursorIcon::Default), "a stale client request is ignored");
    let on_locker = CursorContext { lock_surface_focused: true, ..locked };
    assert_eq!(choose(on_locker), Choice::Hidden, "the locker may hide it");
}

#[test]
fn a_pointer_lock_hides_the_cursor() {
    let locked = CursorContext { pointer_locked: true, ..ctx(ClientCursor::Named(CursorIcon::Default)) };
    assert_eq!(choose(locked), Choice::Hidden);
    let session = CursorContext { locked: true, ..locked };
    assert_eq!(choose(session), Choice::Named(CursorIcon::Default), "the session lock decides first");
}

#[test]
fn the_cursor_is_loaded_at_its_output_scale() {
    assert_eq!(scaled_size(24, 1.0), 24);
    assert_eq!(scaled_size(24, 2.0), 48);
    assert_eq!(scaled_size(24, 1.25), 30);
    let image = CursorImage {
        source: crate::renderer::cursor::CursorSource::Theme("t".into()),
        key: "t".into(),
        size: (48, 48),
        hotspot: (8, 4),
        scale: 2.0,
        pixels: Pixels::None,
    };
    assert_eq!(image.logical(), ((24.0, 24.0), (4.0, 2.0)));
}

#[test]
fn an_animated_pointer_says_when_its_next_picture_is_due() {
    let cursor = XCursor::from_images(vec![image(24, 100, 1), image(24, 50, 2), image(24, 200, 3)], 24).unwrap();
    assert_eq!(cursor.stays_ms(0), Some(100));
    assert_eq!(cursor.stays_ms(99), Some(1));
    assert_eq!(cursor.stays_ms(100), Some(50));
    assert_eq!(cursor.stays_ms(349), Some(1));
    assert_eq!(cursor.stays_ms(350), Some(100), "and round again");
    let still = XCursor::from_images(vec![image(24, 0, 1)], 24).unwrap();
    assert_eq!(still.stays_ms(12345), None, "a still one never asks");
}
