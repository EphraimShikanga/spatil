use std::path::{Path, PathBuf};

use super::TrayPixmap;

const WANTED: u16 = 32;
const MAX_EDGE: u32 = 256;
/// Some apps ship only one large icon.
const MAX_APP_EDGE: u32 = 1024;
pub const SYMBOLIC_TINT: [u8; 3] = [0xDC, 0xE3, 0xEC];

pub fn icon_source(name: &str) -> Option<TrayPixmap> {
    let path = resolve(name, None)?;
    let mut pixmap = decode(&path)?;
    if is_symbolic(&path) {
        tint(&mut pixmap, SYMBOLIC_TINT);
    }
    Some(pixmap)
}

/// The icon `name` in an `edge` by `edge` box, its shape kept.
pub fn icon_fitted(name: &str, edge: u32) -> Option<TrayPixmap> {
    let size = u16::try_from(edge).ok()?;
    let path = resolve_sized(name, None, size)?;
    let mut pixmap = decode_sized(&path, size, MAX_APP_EDGE)?;
    if is_symbolic(&path) {
        tint(&mut pixmap, SYMBOLIC_TINT);
    }
    fitted(&pixmap, edge)
}

fn fitted(icon: &TrayPixmap, edge: u32) -> Option<TrayPixmap> {
    use resvg::tiny_skia::{FilterQuality, IntSize, Pixmap, PixmapPaint, Transform};
    // The channels' order doesn't matter to a resize.
    let mut source = Pixmap::from_vec(icon.bgra.clone(), IntSize::from_wh(icon.width, icon.height)?)?;
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() };
    // Bilinear reads four pixels, so a big reduction goes by halves.
    while source.width().max(source.height()) >= edge * 2 {
        let mut half = Pixmap::new(source.width().div_ceil(2), source.height().div_ceil(2))?;
        half.draw_pixmap(0, 0, source.as_ref(), &paint, Transform::from_scale(0.5, 0.5), None);
        source = half;
    }
    let (w, h) = (source.width() as f32, source.height() as f32);
    let k = edge as f32 / w.max(h);
    let (dx, dy) = ((edge as f32 - w * k) / 2.0, (edge as f32 - h * k) / 2.0);
    let mut out = Pixmap::new(edge, edge)?;
    out.draw_pixmap(0, 0, source.as_ref(), &paint, Transform::from_row(k, 0.0, 0.0, k, dx, dy), None);
    Some(TrayPixmap { width: edge, height: edge, bgra: out.take() })
}

pub fn resolve(name: &str, theme_path: Option<&str>) -> Option<PathBuf> {
    resolve_sized(name, theme_path, WANTED)
}

fn resolve_sized(name: &str, theme_path: Option<&str>, size: u16) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }

    let direct = Path::new(name);
    if direct.is_absolute() && direct.is_file() {
        return Some(direct.to_path_buf());
    }

    if let Some(dir) = theme_path
        && let Some(found) = search_dir(Path::new(dir), name)
    {
        return Some(found);
    }

    for theme in theme_candidates() {
        if let Some(found) = freedesktop_icons::lookup(name)
            .with_size(size)
            .with_theme(&theme)
            .with_cache()
            .find()
        {
            return Some(found);
        }
    }
    freedesktop_icons::lookup(name).with_size(size).with_cache().find()
}

fn theme_candidates() -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |name: String| {
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    };
    if let Ok(theme) = std::env::var("SPATIL_ICON_THEME") {
        push(theme);
    }
    if let Some(theme) = gtk_icon_theme() {
        push(theme);
    }
    for fallback in ["Adwaita", "breeze", "Papirus", "hicolor"] {
        push(fallback.to_string());
    }
    out
}

fn gtk_icon_theme() -> Option<String> {
    let base = dirs::config_dir()?;
    for version in ["gtk-4.0", "gtk-3.0"] {
        let Ok(text) = std::fs::read_to_string(base.join(version).join("settings.ini")) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            if let Some(value) = line.strip_prefix("gtk-icon-theme-name") {
                let value = value.trim_start_matches([' ', '=']).trim();
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

fn search_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    for ext in ["png", "svg", "xpm"] {
        let direct = dir.join(format!("{name}.{ext}"));
        if direct.is_file() {
            return Some(direct);
        }
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir()
            && let Some(found) = search_dir(&path, name)
        {
            return Some(found);
        }
    }
    None
}

pub fn decode(path: &Path) -> Option<TrayPixmap> {
    decode_sized(path, WANTED, MAX_EDGE)
}

fn decode_sized(path: &Path, size: u16, max_edge: u32) -> Option<TrayPixmap> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => decode_png(path, max_edge),
        "svg" | "svgz" => render_svg(path, size),
        _ => {
            tracing::debug!("no decoder for {}", path.display());
            None
        }
    }
}

pub fn is_symbolic(path: &Path) -> bool {
    path.file_stem()
        .is_some_and(|s| s.to_string_lossy().ends_with("-symbolic"))
}

pub fn tint(pixmap: &mut TrayPixmap, rgb: [u8; 3]) {
    for px in pixmap.bgra.chunks_exact_mut(4) {
        px[0] = rgb[2];
        px[1] = rgb[1];
        px[2] = rgb[0];
    }
}

fn render_svg(path: &Path, size: u16) -> Option<TrayPixmap> {
    let data = std::fs::read(path).ok()?;
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default())
        .map_err(|err| tracing::debug!("unparseable svg {}: {err}", path.display()))
        .ok()?;

    let (w, h) = (tree.size().width(), tree.size().height());
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let scale = (size as f32 / w.max(h)).min(8.0);
    let (out_w, out_h) = (
        ((w * scale).round() as u32).clamp(1, MAX_EDGE),
        ((h * scale).round() as u32).clamp(1, MAX_EDGE),
    );

    let mut pixmap = resvg::tiny_skia::Pixmap::new(out_w, out_h)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );

    let mut bgra = Vec::with_capacity((out_w * out_h) as usize * 4);
    for px in pixmap.data().chunks_exact(4) {
        bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    Some(TrayPixmap { width: out_w, height: out_h, bgra })
}

fn decode_png(path: &Path, max_edge: u32) -> Option<TrayPixmap> {
    let file = std::fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;

    let info = reader.info();
    let (width, height) = (info.width, info.height);
    if width == 0 || height == 0 || width > max_edge || height > max_edge {
        tracing::debug!("skipping {}: {width}x{height} is out of range", path.display());
        return None;
    }
    let color = info.color_type;

    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..frame.buffer_size()];

    let channels = match color {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        png::ColorType::Indexed => return None,
    };
    let expected = (width as usize) * (height as usize) * channels;
    if data.len() < expected {
        return None;
    }

    let mut bgra = Vec::with_capacity((width * height) as usize * 4);
    for px in data[..expected].chunks_exact(channels) {
        let (r, g, b, a) = match channels {
            4 => (px[0], px[1], px[2], px[3]),
            3 => (px[0], px[1], px[2], 0xFF),
            2 => (px[0], px[0], px[0], px[1]),
            _ => (px[0], px[0], px[0], 0xFF),
        };
        bgra.extend_from_slice(&[b, g, r, a]);
    }

    Some(TrayPixmap { width, height, bgra })
}

#[cfg(test)]
#[path = "../tests/tray/icon.rs"]
mod tests;
