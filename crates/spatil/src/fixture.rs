pub mod capture;
pub mod drawer;
pub mod light;
pub mod moving;
pub mod password;
pub mod snapshot;
pub mod widgets;

/// Handles `--hud-snapshot DIR [--fixture design|larger [--screen NAME] [--hud-frame]]` and
/// `--hud-snapshot DIR --fixture drawer|capture|light|password [--behind DIR]` and
/// `--hud-snapshot DIR --fixture widgets|moving|states`; false when it was not asked for.
pub fn run_from_args() -> bool {
    let Some(dir) = std::env::args().skip_while(|a| a != "--hud-snapshot").nth(1) else {
        return false;
    };
    crate::backend::choose_headless();
    crate::backend::leave_the_desktop();
    let fixture = std::env::args().skip_while(|a| a != "--fixture").nth(1);
    match fixture.as_deref() {
        Some("design") => {
            let only = std::env::args().skip_while(|a| a != "--screen").nth(1);
            let frames = std::env::args().any(|a| a == "--hud-frame");
            snapshot::run_design_fixture(std::path::Path::new(&dir), only.as_deref(), frames)
        }
        Some("larger") => {
            let only = std::env::args().skip_while(|a| a != "--screen").nth(1);
            snapshot::run_larger_fixture(std::path::Path::new(&dir), only.as_deref())
        }
        Some("drawer") => {
            let behind = std::env::args().skip_while(|a| a != "--behind").nth(1);
            drawer::run(std::path::Path::new(&dir), behind.as_deref().map(std::path::Path::new))
        }
        Some("capture") => {
            let behind = std::env::args().skip_while(|a| a != "--behind").nth(1).unwrap_or_else(|| dir.clone());
            capture::run(std::path::Path::new(&dir), std::path::Path::new(&behind))
        }
        Some("light") => {
            let behind = std::env::args().skip_while(|a| a != "--behind").nth(1).unwrap_or_else(|| dir.clone());
            light::run(std::path::Path::new(&dir), std::path::Path::new(&behind))
        }
        Some("password") => {
            let behind = std::env::args().skip_while(|a| a != "--behind").nth(1).unwrap_or_else(|| dir.clone());
            password::run(std::path::Path::new(&dir), std::path::Path::new(&behind))
        }
        Some("widgets") => widgets::run(std::path::Path::new(&dir)),
        Some("moving") => moving::run_moving(std::path::Path::new(&dir)),
        Some("states") => moving::run_states(std::path::Path::new(&dir)),
        Some(other) => eprintln!("hud-snapshot: unknown fixture {other:?}; try `design`, `larger`, `drawer`, `capture`, `light`, `password`, `widgets`, `moving` or `states`"),
        None => snapshot::run(std::path::Path::new(&dir)),
    }
    true
}
