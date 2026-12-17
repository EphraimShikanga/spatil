//! Spatil Settings, a Wayland client that edits spatil.toml (`spatil::settings`).

fn main() {
    tracing_subscriber::fmt::init();
    #[cfg(feature = "design-fixture")]
    if spatil::settings::snapshot::run_from_args() {
        return;
    }
    spatil::settings::app::run();
}
