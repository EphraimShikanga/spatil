use std::path::Path;

use crate::SpatilConfig;

pub const EXAMPLE_CONFIG: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/spatil.toml"));
const EXAMPLE_HOOKS: &[(&str, &str)] = &[
    ("auto_place.py", include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/hooks/auto_place.py"))),
    ("place_next.py", include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/hooks/place_next.py"))),
];

/// Writes the example config and hook into the config directory on first run,
/// unless `SPATIL_NO_BOOTSTRAP` is set (for packagers who place files
/// themselves) or a `spatil.toml` already exists. Never overwrites user files;
/// failures are logged, not fatal — the compositor runs on built-in defaults
/// regardless.
pub fn bootstrap_config_dir() {
    if std::env::var_os("SPATIL_NO_BOOTSTRAP").is_some() {
        return;
    }
    let (Some(config_path), Some(config_dir)) =
        (SpatilConfig::config_path(), SpatilConfig::config_dir())
    else {
        return;
    };
    if config_path.exists() {
        return;
    }

    let hooks_dir = config_dir.join("hooks");
    if let Err(err) = std::fs::create_dir_all(&hooks_dir) {
        tracing::warn!("bootstrap: could not create {} ({err})", hooks_dir.display());
        return;
    }

    if let Err(err) = std::fs::write(&config_path, EXAMPLE_CONFIG) {
        tracing::warn!("bootstrap: could not write {} ({err})", config_path.display());
        return;
    }
    tracing::info!("wrote starter config to {}", config_path.display());

    for (name, contents) in EXAMPLE_HOOKS {
        let hook_path = hooks_dir.join(name);
        match write_executable(&hook_path, contents) {
            Ok(()) => tracing::info!("wrote example hook to {}", hook_path.display()),
            Err(err) => tracing::warn!("bootstrap: could not write {} ({err})", hook_path.display()),
        }
    }
}

fn write_executable(path: &Path, contents: &str) -> std::io::Result<()> {
    std::fs::write(path, contents)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}
