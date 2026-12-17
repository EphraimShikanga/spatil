//! The design's own icons (`spatil/assets/icons/familiar/`), rasterised with resvg per HUD scale.

#[derive(Debug, Clone)]
pub struct Pixmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

macro_rules! svg {
    ($file:literal) => {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/icons/familiar/", $file))
    };
}

/// (name, markup, spec screen, spec node): each file is that node's `<svg>`, verbatim but for
/// an added `xmlns` and dropped aria attributes.
const ICONS: &[(&str, &str, &str, usize)] = &[
    ("tray-cloud", svg!("tray-cloud.svg"), "Main", 7),
    ("tray-chat", svg!("tray-chat.svg"), "Main", 9),
    ("tray-shield", svg!("tray-shield.svg"), "Main", 11),
    ("alerts", svg!("alerts.svg"), "Main", 14),
    ("calendar", svg!("calendar.svg"), "Main", 17),
    ("windows", svg!("windows.svg"), "Main", 20),
    ("map", svg!("map.svg"), "Main", 23),
    ("wifi", svg!("wifi.svg"), "Main", 30),
    ("chevron", svg!("chevron.svg"), "Main", 35),
    ("bluetooth", svg!("bluetooth.svg"), "Main", 39),
    ("battery", svg!("battery.svg"), "Main", 49),
    ("focus", svg!("focus.svg"), "Main", 57),
    ("night-light", svg!("night-light.svg"), "Main", 64),
    ("keep-awake", svg!("keep-awake.svg"), "Main", 68),
    ("capture", svg!("capture.svg"), "Main", 76),
    ("volume", svg!("volume.svg"), "Main", 80),
    ("chevron-small", svg!("chevron-small.svg"), "Main", 85),
    ("brightness", svg!("brightness.svg"), "Main", 87),
    ("settings", svg!("settings.svg"), "Main", 99),
    ("power", svg!("power.svg"), "Main", 101),
    ("back", svg!("back.svg"), "Wifi", 7),
    ("wifi-current", svg!("wifi-current.svg"), "Wifi", 13),
    ("signal-strong", svg!("signal-strong.svg"), "Wifi", 24),
    ("lock", svg!("lock.svg"), "Wifi", 26),
    ("signal-good", svg!("signal-good.svg"), "Wifi", 29),
    ("signal-fair", svg!("signal-fair.svg"), "Wifi", 39),
    ("signal-weak", svg!("signal-weak.svg"), "Wifi", 43),
    ("bt-headphones", svg!("bt-headphones.svg"), "Bluetooth", 17),
    ("bt-keyboard", svg!("bt-keyboard.svg"), "Bluetooth", 25),
    ("bt-speaker", svg!("bt-speaker.svg"), "Bluetooth", 35),
    ("bt-phone", svg!("bt-phone.svg"), "Bluetooth", 46),
    ("bt-device", svg!("bt-device.svg"), "", 0),
    ("out-speakers", svg!("out-speakers.svg"), "Sound", 11),
    ("check", svg!("check.svg"), "Sound", 13),
    ("out-headphones", svg!("out-headphones.svg"), "Sound", 15),
    ("out-monitor", svg!("out-monitor.svg"), "Sound", 18),
    ("mic", svg!("mic.svg"), "Sound", 46),
    ("mode-saver", svg!("mode-saver.svg"), "Power", 20),
    ("mode-balanced", svg!("mode-balanced.svg"), "Power", 22),
    ("mode-performance", svg!("mode-performance.svg"), "Power", 24),
    ("session-lock", svg!("session-lock.svg"), "Session", 11),
    ("session-sleep", svg!("session-sleep.svg"), "Session", 16),
    ("log-out", svg!("log-out.svg"), "Session", 22),
    ("restart", svg!("restart.svg"), "Session", 25),
    ("shut-down", svg!("shut-down.svg"), "Session", 29),
    ("chevron-down", svg!("chevron-down.svg"), "Capture", 38),
    ("privacy-mic", svg!("privacy-mic.svg"), "Privacy", 15),
    ("privacy-screen", svg!("privacy-screen.svg"), "Privacy", 21),
    ("privacy-camera", svg!("privacy-camera.svg"), "", 0),
    ("alert-message", svg!("alert-message.svg"), "Alerts", 25),
    ("alert-system", svg!("alert-system.svg"), "Alerts", 13),
    ("alert-download", svg!("alert-download.svg"), "Alerts", 37),
    ("earlier-calendar", svg!("earlier-calendar.svg"), "Alerts", 49),
    ("earlier-battery", svg!("earlier-battery.svg"), "Alerts", 53),
    ("chevron-left", svg!("chevron-left.svg"), "Calendar", 12),
    ("chevron-right", svg!("chevron-right.svg"), "Calendar", 14),
    ("arrow-down", svg!("arrow-down.svg"), "Windows", 54),
    ("arrow-left", svg!("arrow-left.svg"), "Windows", 69),
    ("arrow-right", svg!("arrow-right.svg"), "Windows", 74),
    ("zoom-out", svg!("zoom-out.svg"), "Map", 35),
    ("zoom-in", svg!("zoom-in.svg"), "Map", 37),
    ("centre", svg!("centre.svg"), "Map", 39),
    ("suggest-group", svg!("suggest-group.svg"), "AgentAsk", 14),
    ("suggest-back", svg!("suggest-back.svg"), "AgentAsk", 17),
    ("suggest-morning", svg!("suggest-morning.svg"), "AgentAsk", 20),
    ("send", svg!("send.svg"), "AgentAsk", 27),
    ("check-dark", svg!("check-dark.svg"), "AgentRun", 16),
    ("nav-world", svg!("nav-world.svg"), "SettingsScene", 7),
    ("nav-familiar", svg!("nav-familiar.svg"), "SettingsScene", 9),
    ("nav-agent", svg!("nav-agent.svg"), "SettingsScene", 11),
    ("nav-motion", svg!("nav-motion.svg"), "SettingsScene", 13),
    ("nav-navigation", svg!("nav-navigation.svg"), "SettingsScene", 15),
    ("nav-sound", svg!("nav-sound.svg"), "SettingsScene", 17),
    ("nav-displays", svg!("nav-displays.svg"), "SettingsScene", 19),
    ("nav-keyboard", svg!("nav-keyboard.svg"), "SettingsScene", 21),
    ("nav-startup", svg!("nav-startup.svg"), "SettingsScene", 23),
    ("recline", svg!("recline.svg"), "SettingsScene", 57),
    ("chevron-down-12", svg!("chevron-down-12.svg"), "SettingsFamiliar", 68),
    ("lock-small", svg!("lock-small.svg"), "SettingsAgent", 79),
    ("face-analog", svg!("face-analog.svg"), "SettingsFamiliar", 44),
    ("level-muted", svg!("level-muted.svg"), "Level", 20),
    ("level-mic-off", svg!("level-mic-off.svg"), "Level", 46),
    ("level-keyboard", svg!("level-keyboard.svg"), "Level", 58),
];

/// The World toggle's glyph, the design's CSS 3D plane projected (`tests/familiar_world_grid_svg.py`).
const WORLD_GRID: &str = svg!("world-grid.svg");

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

/// The key of one rendering of an icon: its scale, colour substitutions and fitted size.
pub fn variant_key(name: &str, scale: f32, recolor: &[(String, String)], fit: Option<(f32, f32)>) -> String {
    let mut key = key(name, scale);
    for (from, to) in recolor {
        key.push_str(&format!(":{from}>{to}"));
    }
    if let Some((w, h)) = fit {
        key.push_str(&format!(":{w}x{h}"));
    }
    key
}

/// The markup with every `from` colour replaced by its `to`.
pub fn recolored(svg: &str, recolor: &[(String, String)]) -> String {
    recolor.iter().fold(svg.to_string(), |s, (from, to)| s.replace(from.as_str(), to.as_str()))
}

/// An icon rasterised at `scale`, recoloured, at its own size or fitted into `fit`.
pub fn render(name: &str, scale: f32, recolor: &[(String, String)], fit: Option<(f32, f32)>) -> Option<Pixmap> {
    let svg = recolored(markup(name)?, recolor);
    match fit {
        None => rasterize(&svg, scale),
        Some((w, h)) => rasterize_fit(&svg, w, h, scale),
    }
}

/// Rasterises into a `w`x`h` box (logical) at `scale`, aspect kept and centred (SVG `meet`).
pub fn rasterize_fit(svg: &str, w: f32, h: f32, scale: f32) -> Option<Pixmap> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let (pw, ph) = ((w * scale).round().max(1.0) as u32, (h * scale).round().max(1.0) as u32);
    let k = (w / size.width()).min(h / size.height()) * scale;
    let (ox, oy) = ((pw as f32 - size.width() * k) * 0.5, (ph as f32 - size.height() * k) * 0.5);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph)?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_row(k, 0.0, 0.0, k, ox, oy), &mut pixmap.as_mut());
    Some(bgra(&pixmap))
}

fn bgra(pixmap: &resvg::tiny_skia::Pixmap) -> Pixmap {
    let mut out = Vec::with_capacity(pixmap.data().len());
    for px in pixmap.data().chunks_exact(4) {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    Pixmap { width: pixmap.width(), height: pixmap.height(), bgra: out }
}

/// Rasterises at `scale` times the icon's own size, into the BGRA the HUD quads take.
pub fn rasterize(svg: &str, scale: f32) -> Option<Pixmap> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default())
        .map_err(|err| tracing::warn!("design icon does not parse: {err}"))
        .ok()?;
    let size = tree.size();
    let (w, h) = ((size.width() * scale).round() as u32, (size.height() * scale).round() as u32);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w.max(1), h.max(1))?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(bgra(&pixmap))
}

#[cfg(test)]
mod tests {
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
}
