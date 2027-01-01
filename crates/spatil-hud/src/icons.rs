//! The design's own icons (`spatil/assets/icons/shell/`), rasterised with resvg per HUD scale.

use crate::tone::{Look, Tone};

/// One thing changed in an icon's markup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Swap {
    Ink(Tone, Tone),
    /// The width of its lines, as the markup writes it.
    Line(&'static str, &'static str),
}

impl From<(Tone, Tone)> for Swap {
    fn from((from, to): (Tone, Tone)) -> Self {
        Self::Ink(from, to)
    }
}

/// The icon as it is.
pub const NONE: [Swap; 0] = [];

#[derive(Debug, Clone)]
pub struct Pixmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

macro_rules! svg {
    ($file:literal) => {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/icons/shell/", $file))
    };
}

/// Each icon's name and markup.
const ICONS: &[(&str, &str)] = &[
    ("tray-cloud", svg!("tray-cloud.svg")),
    ("tray-chat", svg!("tray-chat.svg")),
    ("tray-shield", svg!("tray-shield.svg")),
    ("alerts", svg!("alerts.svg")),
    ("calendar", svg!("calendar.svg")),
    ("windows", svg!("windows.svg")),
    ("map", svg!("map.svg")),
    ("wifi", svg!("wifi.svg")),
    ("chevron", svg!("chevron.svg")),
    ("bluetooth", svg!("bluetooth.svg")),
    ("battery", svg!("battery.svg")),
    ("focus", svg!("focus.svg")),
    ("night-light", svg!("night-light.svg")),
    ("keep-awake", svg!("keep-awake.svg")),
    ("capture", svg!("capture.svg")),
    ("volume", svg!("volume.svg")),
    ("volume-none", svg!("volume-none.svg")),
    ("volume-full", svg!("volume-full.svg")),
    ("chevron-small", svg!("chevron-small.svg")),
    ("brightness", svg!("brightness.svg")),
    ("apps", svg!("apps.svg")),
    ("settings", svg!("settings.svg")),
    ("power", svg!("power.svg")),
    ("back", svg!("back.svg")),
    ("wifi-current", svg!("wifi-current.svg")),
    ("signal-strong", svg!("signal-strong.svg")),
    ("lock", svg!("lock.svg")),
    ("signal-good", svg!("signal-good.svg")),
    ("signal-fair", svg!("signal-fair.svg")),
    ("signal-weak", svg!("signal-weak.svg")),
    ("bt-headphones", svg!("bt-headphones.svg")),
    ("bt-keyboard", svg!("bt-keyboard.svg")),
    ("bt-speaker", svg!("bt-speaker.svg")),
    ("bt-phone", svg!("bt-phone.svg")),
    ("bt-device", svg!("bt-device.svg")),
    ("out-speakers", svg!("out-speakers.svg")),
    ("check", svg!("check.svg")),
    ("out-headphones", svg!("out-headphones.svg")),
    ("out-monitor", svg!("out-monitor.svg")),
    ("mic", svg!("mic.svg")),
    ("mode-saver", svg!("mode-saver.svg")),
    ("mode-balanced", svg!("mode-balanced.svg")),
    ("mode-performance", svg!("mode-performance.svg")),
    ("session-lock", svg!("session-lock.svg")),
    ("session-sleep", svg!("session-sleep.svg")),
    ("log-out", svg!("log-out.svg")),
    ("restart", svg!("restart.svg")),
    ("shut-down", svg!("shut-down.svg")),
    ("chevron-down", svg!("chevron-down.svg")),
    ("privacy-mic", svg!("privacy-mic.svg")),
    ("privacy-screen", svg!("privacy-screen.svg")),
    ("record", svg!("record.svg")),
    ("privacy-camera", svg!("privacy-camera.svg")),
    ("alert-message", svg!("alert-message.svg")),
    ("alert-system", svg!("alert-system.svg")),
    ("alert-download", svg!("alert-download.svg")),
    ("earlier-calendar", svg!("earlier-calendar.svg")),
    ("earlier-battery", svg!("earlier-battery.svg")),
    ("chevron-left", svg!("chevron-left.svg")),
    ("chevron-right", svg!("chevron-right.svg")),
    ("arrow-down", svg!("arrow-down.svg")),
    ("arrow-left", svg!("arrow-left.svg")),
    ("arrow-right", svg!("arrow-right.svg")),
    ("zoom-out", svg!("zoom-out.svg")),
    ("zoom-in", svg!("zoom-in.svg")),
    ("centre", svg!("centre.svg")),
    ("suggest-group", svg!("suggest-group.svg")),
    ("suggest-back", svg!("suggest-back.svg")),
    ("suggest-morning", svg!("suggest-morning.svg")),
    ("send", svg!("send.svg")),
    ("check-dark", svg!("check-dark.svg")),
    ("nav-world", svg!("nav-world.svg")),
    ("nav-orb", svg!("nav-orb.svg")),
    ("nav-agent", svg!("nav-agent.svg")),
    ("nav-motion", svg!("nav-motion.svg")),
    ("nav-navigation", svg!("nav-navigation.svg")),
    ("nav-sound", svg!("nav-sound.svg")),
    ("nav-displays", svg!("nav-displays.svg")),
    ("nav-keyboard", svg!("nav-keyboard.svg")),
    ("nav-startup", svg!("nav-startup.svg")),
    ("recline", svg!("recline.svg")),
    ("chevron-down-12", svg!("chevron-down-12.svg")),
    ("lock-small", svg!("lock-small.svg")),
    ("face-analog", svg!("face-analog.svg")),
    ("timer", svg!("timer.svg")),
    ("level-muted", svg!("level-muted.svg")),
    ("level-mic-off", svg!("level-mic-off.svg")),
    ("level-keyboard", svg!("level-keyboard.svg")),
    ("idle-lock", svg!("idle-lock.svg")),
    ("idle-screen-off", svg!("idle-screen-off.svg")),
    ("idle-sleep", svg!("idle-sleep.svg")),
    ("world-one", svg!("world-one.svg")),
    ("world-each", svg!("world-each.svg")),
    ("world-mirror", svg!("world-mirror.svg")),
];

/// The World toggle's glyph, the design's CSS 3D plane projected (`tests/world_grid_svg.py`).
const WORLD_GRID: &str = svg!("world-grid.svg");

pub fn markup(name: &str) -> Option<&'static str> {
    if name == "world-grid" {
        return Some(WORLD_GRID);
    }
    ICONS.iter().find(|(n, _)| *n == name).map(|(_, svg)| *svg)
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
pub fn variant_key(name: &str, scale: f32, recolor: &[Swap], fit: Option<(f32, f32)>) -> String {
    let mut key = key(name, scale);
    key.push_str(&Look::worn().name());
    for swap in recolor {
        match swap {
            Swap::Ink(from, to) => key.push_str(&format!(":{from}>{to}")),
            Swap::Line(from, to) => key.push_str(&format!(":{from}>{to}")),
        }
    }
    if let Some((w, h)) = fit {
        key.push_str(&format!(":{w}x{h}"));
    }
    key
}

/// The markup as this look and `recolor` have it. Each colour is replaced once, so that one's new colour is never taken for another's old one.
pub fn recolored(svg: &str, recolor: &[Swap]) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    'next: while let Some(first) = rest.chars().next() {
        for swap in recolor {
            let (from, to) = match swap {
                Swap::Ink(from, to) => (from.design(), to.to_string()),
                Swap::Line(from, to) => (*from, to.to_string()),
            };
            if let Some(after) = rest.strip_prefix(from) {
                out.push_str(&to);
                rest = after;
                continue 'next;
            }
        }
        if let Some(tone) = rest.get(..7).and_then(Tone::in_icon) {
            out.push_str(&tone.to_string());
            rest = &rest[7..];
            continue;
        }
        out.push(first);
        rest = &rest[first.len_utf8()..];
    }
    out
}

/// An icon rasterised at `scale`, recoloured, at its own size or fitted into `fit`.
pub fn render(name: &str, scale: f32, recolor: &[Swap], fit: Option<(f32, f32)>) -> Option<Pixmap> {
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
#[path = "tests/icons.rs"]
mod tests;
