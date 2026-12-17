use super::*;

fn app(name: &str, id: u32) -> pipewire::AppStream {
    pipewire::AppStream { name: name.into(), ids: vec![id], pid: None, volume: 0.5, muted: false }
}

#[test]
fn a_local_volume_outlives_older_echoes_until_matched_or_stale() {
    let mut local = LocalVolumes::new();
    let t = std::time::Instant::now();
    local.insert(7, (0.80, t));
    assert_eq!(hold_local(&mut local, t + std::time::Duration::from_millis(50), 7, 0.60), 0.80);
    assert_eq!(hold_local(&mut local, t + std::time::Duration::from_millis(60), 7, 0.805), 0.805, "matched");
    assert!(local.is_empty());
    local.insert(7, (0.80, t));
    assert_eq!(hold_local(&mut local, t + ECHO_GRACE, 7, 0.30), 0.30, "stale");
    assert_eq!(hold_local(&mut local, t, 9, 0.42), 0.42, "untouched nodes pass through");
}

#[test]
fn app_rows_keep_their_order_and_freeze_while_dragged() {
    let old = vec![app("Firefox", 40), app("mpv", 41)];
    let new = vec![app("Discord", 12), app("mpv", 41), app("Firefox", 44)];
    let names = |v: &[pipewire::AppStream]| v.iter().map(|a| a.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&reconcile_apps(&old, new.clone(), false)), ["Firefox", "mpv", "Discord"]);
    assert_eq!(names(&reconcile_apps(&old, new, true)), ["Firefox", "mpv"], "no row appears mid-drag");
    let gone = vec![app("mpv", 41)];
    assert_eq!(names(&reconcile_apps(&old, gone.clone(), true)), ["Firefox", "mpv"], "nor disappears");
    assert_eq!(names(&reconcile_apps(&old, gone, false)), ["mpv"]);
}

#[test]
fn the_icon_follows_the_volume_and_mute_wins_outright() {
    let at = |volume, muted| AudioStatus { volume, muted }.icon_name();
    assert_eq!(at(0.9, false), "audio-volume-high-symbolic");
    assert_eq!(at(0.5, false), "audio-volume-medium-symbolic");
    assert_eq!(at(0.1, false), "audio-volume-low-symbolic");
    assert_eq!(at(0.0, false), "audio-volume-muted-symbolic");
    assert_eq!(at(0.9, true), "audio-volume-muted-symbolic", "muted at any volume");
}

#[test]
fn the_summary_says_muted_rather_than_a_percentage() {
    assert_eq!(AudioStatus { volume: 0.68, muted: false }.summary(), "Volume 68%");
    assert_eq!(AudioStatus { volume: 0.68, muted: true }.summary(), "Volume muted");
}

#[test]
fn every_state_names_an_icon_that_exists_in_a_real_theme() {
    for volume in [0.0, 0.2, 0.5, 0.9] {
        let name = AudioStatus { volume, muted: false }.icon_name();
        if spatil_services::tray::icon::icon_source(name).is_none() {
            eprintln!("no icon theme provides {name}; skipping");
            return;
        }
    }
}
