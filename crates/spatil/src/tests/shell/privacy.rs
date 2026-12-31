use super::*;

#[test]
fn a_window_is_found_by_pid_then_by_app_id() {
    let windows = [
        (Some(10), Some("foot")),
        (Some(20), Some("org.mozilla.firefox")),
        (None, Some("discord")),
        (None, Some("google-chrome")),
    ];
    assert_eq!(pick_window(&windows, &[20], "Anything"), Some(1), "pid first");
    assert_eq!(pick_window(&windows, &[77, 10], "Anything"), Some(0), "a child's parent owns the window");
    assert_eq!(pick_window(&windows, &[99], "Discord"), Some(2), "app_id, ignoring case");
    assert_eq!(pick_window(&windows, &[], "Firefox"), Some(1), "the app_id's last part");
    assert_eq!(pick_window(&windows, &[], "Google Chrome"), Some(3), "spaces and dashes don't count");
    assert_eq!(pick_window(&windows, &[99], "Zoom"), None);
}

#[test]
fn the_lineage_walks_parents_on_a_fake_proc() {
    let root = std::env::temp_dir().join(format!("spatil-proc-lineage-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (pid, ppid) in [(300, 200), (200, 100), (100, 1)] {
        std::fs::create_dir_all(root.join(pid.to_string())).unwrap();
        std::fs::write(root.join(pid.to_string()).join("stat"), format!("{pid} (my (odd) app) S {ppid} {pid} {pid} 0")).unwrap();
    }
    assert_eq!(lineage(&root, 300), vec![300, 200, 100]);
    assert_eq!(lineage(&root, 999), vec![999]);
    std::fs::remove_dir_all(&root).unwrap();
}
