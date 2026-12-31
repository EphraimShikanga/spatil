use spatil::{backend, familiar, log_ring};
use spatil_config::SpatilConfig;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "msg") {
        std::process::exit(msg(&args[1..]));
    }
    if args.first().is_some_and(|a| a == "pick-share") {
        std::process::exit(spatil::pick_share::run());
    }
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

    backend::leave_the_desktop();
    let config = SpatilConfig::load();

    // Autostart entries and keybinding `exec`s inherit this so hooks find the
    // socket without hardcoding its name.
    unsafe {
        std::env::set_var("SPATIL_SOCKET", &config.general.socket_name);
        if !config.shell.icon_theme.is_empty() {
            std::env::set_var("SPATIL_ICON_THEME", &config.shell.icon_theme);
        }
    }

    // SIGTERM (systemd stopping the service) and SIGINT quit cleanly through the event loop,
    // which reads them from a signalfd. Blocked here, before any thread exists, so no thread
    // takes the default action instead. std::process resets the mask for children.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
    }

    let warm_started = std::time::Instant::now();
    spatil_hud::text::warm_fonts(move || {
        tracing::info!("fonts ready in {:?}", warm_started.elapsed());
    });

    backend::run(config);
}

/// `spatil msg <command> …`: one command to a running Spatil, printing its answer if it has one.
fn msg(words: &[String]) -> i32 {
    if words.is_empty() || words[0] == "--help" || words[0] == "-h" {
        println!("usage: spatil msg <command> [window] [numbers…] [words…] [-w ID] [--line TEXT]…");
        println!("       spatil msg --list    every command, and what it does");
        return if words.is_empty() { 2 } else { 0 };
    }
    if words[0] == "--list" {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        for group in spatil_ipc::catalogue::GROUPS {
            // A closed pipe (`| head`) just ends the list.
            let _ = writeln!(out, "{group}");
            for c in spatil_ipc::catalogue::COMMANDS.iter().filter(|c| c.group == *group) {
                let _ = writeln!(out, "  {:<22} {}", c.name, c.summary);
            }
        }
        return 0;
    }
    let socket = std::env::var("SPATIL_SOCKET").unwrap_or_else(|_| SpatilConfig::load().general.socket_name);
    let mut words = words.to_vec();
    words[0] = spatil_config::old_names::command(&words[0]).to_string();
    match spatil_ipc::msg::send(&socket, &words, std::time::Duration::from_secs(2)) {
        Ok(Some(event)) => {
            println!("{}", serde_json::to_string_pretty(&event).unwrap_or_default());
            0
        }
        Ok(None) => 0,
        Err(err) => {
            eprintln!("spatil msg: {err}");
            1
        }
    }
}
