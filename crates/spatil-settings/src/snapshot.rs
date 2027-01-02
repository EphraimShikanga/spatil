use std::time::Duration;

use spatil_config::SpatilConfig;
use spatil_hud::hudlog::HudLog;
use spatil_hud::render::HudRenderer;
use spatil_hud::render::snapshot::Snapshotter;

use crate::app::frame;
use crate::settings::{HEIGHT, Section, Settings, Values, WIDTH};

/// Handles `--snapshot DIR`; false when it was not asked for.
pub fn run_from_args() -> bool {
    let args: Vec<String> = std::env::args().collect();
    let Some(i) = args.iter().position(|a| a == "--snapshot") else {
        return false;
    };
    let dir = args.get(i + 1).map_or(".", |s| s.as_str());
    let _ = std::fs::create_dir_all(dir);
    snapshot(std::path::Path::new(dir));
    true
}

/// `--snapshot <dir>`: each designed section offscreen at 1x and 2x on the design's values,
/// with a layout record and the crop of the reference it is (the window at 40,30 in it).
fn snapshot(dir: &std::path::Path) {
    let config = SpatilConfig::load();
    spatil_hud::tone::Look::from_config(&config).wear();
    spatil_hud::text::warm_fonts(|| {});
    while !spatil_hud::text::fonts_ready() {
        std::thread::sleep(Duration::from_millis(10));
    }
    for scale in [1u32, 2] {
        let (w, h) = (WIDTH as u32 * scale, HEIGHT as u32 * scale);
        let mut hud = match HudRenderer::headless((w, h), scale as f32, &config.shell) {
            Ok(h) => h,
            Err(err) => {
                eprintln!("spatil-settings snapshot: {err}");
                return;
            }
        };
        let shooter = match Snapshotter::new(&hud.device, dir, w, h) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("spatil-settings snapshot: {err}");
                return;
            }
        };
        for (section, name, reference) in [
            (Section::World, "settings-world", "SettingsScene"),
            (Section::Orb, "settings-familiar", "SettingsFamiliar"),
            (Section::Agent, "settings-agent", "SettingsAgent"),
        ] {
            let mut settings = Settings::new(Values::design(), None, &config.shell.font);
            settings.section = section;
            let mut log = HudLog::new(scale == 1);
            frame(&mut settings, &mut hud, &mut log);
            let suffix = if scale == 1 { String::new() } else { format!("@{scale}x") };
            let (device, queue) = (hud.device.clone(), hud.queue.clone());
            match shooter.capture(&device, &queue, &format!("{name}{suffix}"), |view| hud.render(view, [0.0, 0.0, 0.0, 1.0])) {
                Ok(path) => println!("{}", path.display()),
                Err(err) => eprintln!("spatil-settings snapshot {name}: {err}"),
            }
            if scale == 1 {
                let _ = std::fs::write(dir.join(format!("{name}.layout.json")), log.json());
                let crop = serde_json::json!({ "reference": reference, "ours": [0.0, 0.0, WIDTH, HEIGHT], "at": [40.0, 30.0] });
                let _ = std::fs::write(dir.join(format!("{name}.crop.json")), crop.to_string());
                for (i, stop) in settings.hits.stops().into_iter().enumerate() {
                    settings.hovered = Some(stop.target.clone());
                    for (state, held) in [("pointer", None), ("held", Some(stop.target))] {
                        settings.held = held;
                        frame(&mut settings, &mut hud, &mut HudLog::new(false));
                        if let Err(err) = shooter.capture(&device, &queue, &format!("{name}-{state}-{i:02}"), |view| hud.render(view, [0.0, 0.0, 0.0, 1.0])) {
                            eprintln!("spatil-settings snapshot {name}: {err}");
                        }
                    }
                }
            }
        }
    }
}
