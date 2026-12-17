use spatil::{backend, familiar, log_ring};
use spatil_config::SpatilConfig;

fn main() {
    log_ring::init();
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

    spatil_config::bootstrap_config_dir();
    if std::env::args().any(|a| a == "--network-probe") {
        spatil_services::network::probe();
        return;
    }
    if std::env::args().any(|a| a == "--tray-probe") {
        familiar::tray::probe();
        return;
    }
    #[cfg(feature = "design-fixture")]
    if spatil::fixture::run_from_args() {
        return;
    }
    if std::env::args().any(|a| a == "--font-probe") {
        let config = SpatilConfig::load();
        spatil_hud::text::probe(&config.shell.font, config.shell.font_size);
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
    spatil_hud::text::warm_fonts(move || {
        tracing::info!("fonts ready in {:?}", warm_started.elapsed());
    });

    backend::run(config);
}
