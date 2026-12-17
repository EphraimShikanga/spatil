pub mod control;
pub mod snapshot;

/// Handles `--hud-snapshot DIR [--fixture design [--screen NAME] [--hud-frame]]`; false when it
/// was not asked for.
pub fn run_from_args() -> bool {
    let Some(dir) = std::env::args().skip_while(|a| a != "--hud-snapshot").nth(1) else {
        return false;
    };
    let fixture = std::env::args().skip_while(|a| a != "--fixture").nth(1);
    match fixture.as_deref() {
        Some("design") => {
            let only = std::env::args().skip_while(|a| a != "--screen").nth(1);
            let frames = std::env::args().any(|a| a == "--hud-frame");
            snapshot::run_design_fixture(std::path::Path::new(&dir), only.as_deref(), frames)
        }
        Some(other) => eprintln!("hud-snapshot: unknown fixture {other:?}; try `design`"),
        None => snapshot::run(std::path::Path::new(&dir)),
    }
    true
}
