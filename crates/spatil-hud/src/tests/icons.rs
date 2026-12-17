use super::*;

/// Icons drawn for states the design defines in words only; they have no spec node.
const UNDESIGNED: &[&str] = &["privacy-camera", "bt-device"];

fn as_asset(spec_svg: &str) -> String {
    let mut s = spec_svg.to_string();
    for attr in [r#" aria-hidden="true""#, r#" role="img""#] {
        s = s.replace(attr, "");
    }
    while let Some(start) = s.find(" aria-label=\"") {
        let end = s[start + 13..].find('"').map_or(s.len(), |e| start + 14 + e);
        s.replace_range(start..end, "");
    }
    s.replacen("<svg ", r#"<svg xmlns="http://www.w3.org/2000/svg" "#, 1)
}

#[test]
fn every_icon_file_is_still_its_spec_markup() {
    let screens = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../dev/familiar-design/screens");
    if !screens.exists() {
        eprintln!("skipping: {} is not here", screens.display());
        return;
    }
    for (name, svg, screen, node) in ICONS {
        if UNDESIGNED.contains(name) {
            assert_eq!(*screen, "", "{name} is undesigned, so it names no spec node");
            continue;
        }
        let spec: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(screens.join(format!("{screen}.spec.json"))).unwrap()).unwrap();
        let want = spec["nodes"][*node]["svg"].as_str().unwrap_or_else(|| panic!("{screen} #{node} has no svg"));
        assert_eq!(svg.trim_end(), as_asset(want), "{name}.svg drifted from {screen}.spec.json #{node}");
    }
}

#[test]
fn recolouring_and_fitting_keep_the_markup_otherwise_verbatim() {
    let recolor = vec![("currentColor".to_string(), "#F2F4F8".to_string())];
    let svg = recolored(markup("mode-balanced").unwrap(), &recolor);
    assert!(svg.contains("stroke=\"#F2F4F8\"") && !svg.contains("currentColor"));
    assert_ne!(variant_key("mode-balanced", 2.0, &recolor, None), variant_key("mode-balanced", 2.0, &[], None));
    let fitted = render("suggest-group", 2.0, &[], Some((15.59, 16.0))).unwrap();
    assert_eq!((fitted.width, fitted.height), (31, 32));
}

#[test]
fn every_icon_rasterises_at_its_size_times_the_scale() {
    for (name, svg, ..) in ICONS.iter().chain(std::iter::once(&("world-grid", WORLD_GRID, "", 0))) {
        let (w, h) = size(name).expect("parses");
        for scale in [1.0, 2.0] {
            let icon = rasterize(svg, scale).expect("renders");
            assert_eq!((icon.width, icon.height), ((w * scale).round() as u32, (h * scale).round() as u32), "{name}");
            assert!(icon.bgra.chunks(4).any(|px| px[3] > 0), "{name} draws something");
        }
    }
}
