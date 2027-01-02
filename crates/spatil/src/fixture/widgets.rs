//! The page with every widget on it, in your accent, at both contrasts.

use std::path::Path;
use std::time::Duration;

use spatil_config::SpatilConfig;
use spatil_hud::canvas::{Canvas, commit};
use spatil_hud::hudlog::HudLog;
use spatil_hud::render::HudRenderer;
use spatil_hud::render::snapshot::Snapshotter;
use spatil_hud::sheet;
use spatil_hud::tone::{Look, Tone};

pub fn run(out_dir: &Path) {
    let config = SpatilConfig::load();
    spatil_hud::text::warm_fonts(|| {});
    while !spatil_hud::text::fonts_ready() {
        std::thread::sleep(Duration::from_millis(10));
    }
    for more in [false, true] {
        Look::new(more, &config.shell.accent).wear();
        for scale in [1.0, 2.0] {
            let name = format!("widgets{}{}", if more { "-more" } else { "" }, if scale > 1.0 { "@2x" } else { "" });
            match picture(out_dir, &config, scale, &name) {
                Ok(path) => println!("{}", path.display()),
                Err(err) => eprintln!("hud-snapshot {name}: {err}"),
            }
        }
    }
}

fn picture(out_dir: &Path, config: &SpatilConfig, scale: f32, name: &str) -> Result<std::path::PathBuf, String> {
    let mut canvas = Canvas::new(&config.shell.font, false);
    let size = [sheet::WIDTH, sheet::draw(&mut canvas)].map(|side| (side * scale).ceil() as u32);
    let mut hud = HudRenderer::headless((size[0], size[1]), scale, &config.shell)?;
    commit(&mut hud, &mut HudLog::new(false), canvas);
    let (device, queue) = (hud.device.clone(), hud.queue.clone());
    Snapshotter::new(&device, out_dir, size[0], size[1])?.capture(&device, &queue, name, |view| hud.render(view, Tone::Card.rgba()))
}
