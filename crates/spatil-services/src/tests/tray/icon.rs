use super::*;

#[test]
fn the_theme_chain_always_ends_somewhere_useful() {
    let themes = theme_candidates();
    assert!(themes.contains(&"hicolor".to_string()), "{themes:?}");
    assert!(themes.contains(&"Adwaita".to_string()), "{themes:?}");
    let unique = themes.iter().collect::<std::collections::HashSet<_>>();
    assert_eq!(unique.len(), themes.len(), "no theme is tried twice: {themes:?}");
}

#[test]
fn a_stock_icon_name_resolves_against_an_installed_theme() {
    let Some(found) = resolve("network-wireless", None) else {
        eprintln!("no icon theme installed here; skipping");
        return;
    };
    assert!(found.is_file(), "{found:?}");
    assert!(decode(&found).is_some(), "the resolved icon must decode: {found:?}");
}

#[test]
fn an_empty_name_resolves_to_nothing() {
    assert!(resolve("", None).is_none());
}

#[test]
fn a_nonexistent_absolute_path_is_not_returned() {
    assert!(resolve("/definitely/not/here/icon.png", None).is_none());
}

#[test]
fn a_written_png_round_trips_into_bgra() {
    let dir = std::env::temp_dir().join("spatil-icon-test");
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("probe.png");

    let file = std::fs::File::create(&path).expect("create");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("header");
    writer
        .write_image_data(&[
            0xFF, 0x00, 0x00, 0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF,
            0xFF, 0x80,
        ])
        .expect("write");
    drop(writer);

    let decoded = decode(&path).expect("decode");
    assert_eq!((decoded.width, decoded.height), (2, 2));
    assert_eq!(decoded.bgra.len(), 16);
    assert_eq!(&decoded.bgra[0..4], &[0x00, 0x00, 0xFF, 0xFF]);
    assert_eq!(&decoded.bgra[12..16], &[0xFF, 0xFF, 0xFF, 0x80]);

    let found = resolve(path.to_str().expect("utf8"), None).expect("absolute path");
    assert_eq!(found, path);
    let by_name = resolve("probe", dir.to_str()).expect("theme path search");
    assert_eq!(by_name, path);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn an_svg_is_rasterised_to_premultiplied_bgra() {
    let dir = std::env::temp_dir().join("spatil-icon-test-svg");
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("square.svg");
    std::fs::write(
        &path,
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16">
                 <rect width="16" height="16" fill="#0000ff"/></svg>"##,
    )
    .expect("write");

    let decoded = decode(&path).expect("render");
    assert!(decoded.width > 0 && decoded.height > 0);
    assert_eq!(decoded.bgra.len(), (decoded.width * decoded.height) as usize * 4);
    assert_eq!(&decoded.bgra[0..4], &[0xFF, 0x00, 0x00, 0xFF], "blue, as BGRA");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn malformed_svg_is_refused_rather_than_panicking() {
    let dir = std::env::temp_dir().join("spatil-icon-test-bad");
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("broken.svg");
    std::fs::write(&path, b"not markup at all").expect("write");
    assert!(decode(&path).is_none());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn symbolic_icons_are_recognised_and_recoloured() {
    assert!(is_symbolic(Path::new("/x/network-wireless-symbolic.svg")));
    assert!(!is_symbolic(Path::new("/x/network-wireless.png")));

    let mut pixmap = TrayPixmap {
        width: 1,
        height: 1,
        bgra: vec![0x00, 0x00, 0x00, 0x99],
    };
    tint(&mut pixmap, [0x4A, 0x90, 0xE2]);
    assert_eq!(pixmap.bgra, vec![0xE2, 0x90, 0x4A, 0x99], "alpha survives the tint");
}

#[test]
fn an_icon_is_fitted_with_its_shape_kept() {
    let icon = TrayPixmap { width: 512, height: 256, bgra: vec![255; 512 * 256 * 4] };
    let out = fitted(&icon, 64).expect("fits");
    assert_eq!((out.width, out.height), (64, 64));
    let alpha = |x: usize, y: usize| out.bgra[(y * 64 + x) * 4 + 3];
    assert_eq!((alpha(32, 32), alpha(32, 4), alpha(32, 60)), (255, 0, 0));
}
