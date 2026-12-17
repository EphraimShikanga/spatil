//! Spatil Settings, a Wayland client that edits spatil.toml.

mod app;
mod settings;
#[cfg(feature = "design-fixture")]
mod snapshot;

fn main() {
    tracing_subscriber::fmt::init();
    #[cfg(feature = "design-fixture")]
    if snapshot::run_from_args() {
        return;
    }
    app::run();
}
