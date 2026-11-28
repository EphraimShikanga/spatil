//! Spatil Settings, a Wayland client that edits spatil.toml (`spatil::settings`).

fn main() {
    tracing_subscriber::fmt::init();
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--snapshot") {
        let dir = args.get(i + 1).map_or(".", |s| s.as_str());
        let _ = std::fs::create_dir_all(dir);
        spatil::settings::app::snapshot(std::path::Path::new(dir));
        return;
    }
    spatil::settings::app::run();
}
