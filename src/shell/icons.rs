//! The design's own icons (`spatil/assets/icons/familiar/`), rasterised with resvg per HUD scale.

use crate::shell::tray::TrayPixmap;

/// (name, markup, spec screen, spec node): each file is that node's `<svg>`, verbatim but for
/// an added `xmlns` and dropped aria attributes.
const ICONS: &[(&str, &str, &str, usize)] = &[
    ("tray-cloud", include_str!("../../assets/icons/familiar/tray-cloud.svg"), "Main", 7),
    ("tray-chat", include_str!("../../assets/icons/familiar/tray-chat.svg"), "Main", 9),
    ("tray-shield", include_str!("../../assets/icons/familiar/tray-shield.svg"), "Main", 11),
    ("alerts", include_str!("../../assets/icons/familiar/alerts.svg"), "Main", 14),
    ("calendar", include_str!("../../assets/icons/familiar/calendar.svg"), "Main", 17),
    ("windows", include_str!("../../assets/icons/familiar/windows.svg"), "Main", 20),
    ("map", include_str!("../../assets/icons/familiar/map.svg"), "Main", 23),
    ("wifi", include_str!("../../assets/icons/familiar/wifi.svg"), "Main", 30),
    ("chevron", include_str!("../../assets/icons/familiar/chevron.svg"), "Main", 35),
    ("bluetooth", include_str!("../../assets/icons/familiar/bluetooth.svg"), "Main", 39),
    ("battery", include_str!("../../assets/icons/familiar/battery.svg"), "Main", 49),
    ("focus", include_str!("../../assets/icons/familiar/focus.svg"), "Main", 57),
    ("night-light", include_str!("../../assets/icons/familiar/night-light.svg"), "Main", 64),
    ("keep-awake", include_str!("../../assets/icons/familiar/keep-awake.svg"), "Main", 68),
    ("capture", include_str!("../../assets/icons/familiar/capture.svg"), "Main", 76),
    ("volume", include_str!("../../assets/icons/familiar/volume.svg"), "Main", 80),
    ("chevron-small", include_str!("../../assets/icons/familiar/chevron-small.svg"), "Main", 85),
    ("brightness", include_str!("../../assets/icons/familiar/brightness.svg"), "Main", 87),
    ("settings", include_str!("../../assets/icons/familiar/settings.svg"), "Main", 98),
    ("power", include_str!("../../assets/icons/familiar/power.svg"), "Main", 100),
    ("back", include_str!("../../assets/icons/familiar/back.svg"), "Wifi", 7),
    ("wifi-current", include_str!("../../assets/icons/familiar/wifi-current.svg"), "Wifi", 13),
    ("signal-strong", include_str!("../../assets/icons/familiar/signal-strong.svg"), "Wifi", 24),
    ("lock", include_str!("../../assets/icons/familiar/lock.svg"), "Wifi", 26),
    ("signal-good", include_str!("../../assets/icons/familiar/signal-good.svg"), "Wifi", 29),
    ("signal-fair", include_str!("../../assets/icons/familiar/signal-fair.svg"), "Wifi", 39),
    ("signal-weak", include_str!("../../assets/icons/familiar/signal-weak.svg"), "Wifi", 43),
];

/// The World toggle's glyph, the design's CSS 3D plane projected (`tests/familiar_world_grid_svg.py`).
const WORLD_GRID: &str = include_str!("../../assets/icons/familiar/world-grid.svg");

pub fn markup(name: &str) -> Option<&'static str> {
    if name == "world-grid" {
        return Some(WORLD_GRID);
    }
    ICONS.iter().find(|(n, ..)| *n == name).map(|(_, svg, ..)| *svg)
}

/// The icon's logical size, as its markup declares.
pub fn size(name: &str) -> Option<(f32, f32)> {
    let tree = resvg::usvg::Tree::from_str(markup(name)?, &resvg::usvg::Options::default()).ok()?;
    Some((tree.size().width(), tree.size().height()))
}

/// The key an icon is uploaded under for a HUD scale.
pub fn key(name: &str, scale: f32) -> String {
    format!("dest:icon:{name}@{scale}")
}

/// Rasterises at `scale` times the icon's own size, into the BGRA the HUD quads take.
pub fn rasterize(svg: &str, scale: f32) -> Option<TrayPixmap> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default())
        .map_err(|err| tracing::warn!("design icon does not parse: {err}"))
        .ok()?;
    let size = tree.size();
    let (w, h) = ((size.width() * scale).round() as u32, (size.height() * scale).round() as u32);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w.max(1), h.max(1))?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for px in pixmap.data().chunks_exact(4) {
        bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    Some(TrayPixmap { width: w.max(1), height: h.max(1), bgra })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let screens = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../dev/familiar-design/screens");
        if !screens.exists() {
            eprintln!("skipping: {} is not here", screens.display());
            return;
        }
        for (name, svg, screen, node) in ICONS {
            let spec: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(screens.join(format!("{screen}.spec.json"))).unwrap()).unwrap();
            let want = spec["nodes"][*node]["svg"].as_str().unwrap_or_else(|| panic!("{screen} #{node} has no svg"));
            assert_eq!(svg.trim_end(), as_asset(want), "{name}.svg drifted from {screen}.spec.json #{node}");
        }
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
}
