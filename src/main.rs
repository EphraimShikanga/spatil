mod backend;
mod config;
mod frame_stats;
mod handlers;
mod input;
mod ipc;
mod renderer;
mod scene;
mod shell;
mod state;
mod text;

use config::SpatilConfig;

fn main() {
    tracing_subscriber::fmt::init();
    // The DRM backend blanks the screen, so a panic on stderr is invisible on a TTY.
    // Route it through tracing to land in the same redirectable log stream
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("PANIC: {info}");
        default_hook(info);
    }));
    tracing::info!("Starting Spatil Compositor");

    // Ignoring SIGCHLD makes the kernel auto-reap children, so apps launched by
    // `exec` keybindings don't pile up as zombies.
    unsafe {
        libc::signal(libc::SIGCHLD, libc::SIG_IGN);
    }

    config::bootstrap_config_dir();
    if std::env::args().any(|a| a == "--network-probe") {
        shell::network::probe();
        return;
    }
    if std::env::args().any(|a| a == "--tray-probe") {
        shell::tray::probe();
        return;
    }
    if let Some(dir) = std::env::args().skip_while(|a| a != "--hud-snapshot").nth(1) {
        let fixture = std::env::args().skip_while(|a| a != "--fixture").nth(1);
        match fixture.as_deref() {
            Some("design") => {
                let only = std::env::args().skip_while(|a| a != "--screen").nth(1);
                shell::snapshot::run_design_fixture(std::path::Path::new(&dir), only.as_deref())
            }
            Some(other) => eprintln!("hud-snapshot: unknown fixture {other:?}; try `design`"),
            None => shell::snapshot::run(std::path::Path::new(&dir)),
        }
        return;
    }
    if std::env::args().any(|a| a == "--font-probe") {
        let config = SpatilConfig::load();
        text::probe(&config.shell.font, config.shell.font_size);
        return;
    }

    let config = SpatilConfig::load();

    // Autostart entries and keybinding `exec`s inherit this so hooks find the
    // socket without hardcoding its name.
    unsafe {
        std::env::set_var("SPATIL_SOCKET", &config.general.socket_name);
        if !config.shell.icon_theme.is_empty() {
            std::env::set_var("SPATIL_ICON_THEME", &config.shell.icon_theme);
        }
    }

    let warm_started = std::time::Instant::now();
    text::warm_fonts(move || {
        tracing::info!("fonts ready in {:?}", warm_started.elapsed());
    });

    backend::run(config);
}
