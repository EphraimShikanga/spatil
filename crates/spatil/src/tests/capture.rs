use super::*;

#[test]
fn a_request_past_its_deadline_has_expired() {
    assert!(expired(1_000, 1_001));
    assert!(!expired(1_000, 1_000));
    assert!(!expired(1_000, 999));
}

#[test]
fn stamps_are_zero_padded() {
    assert_eq!(stamp(2026, 3, 7, 9, 5, 1), "2026-03-07_09-05-01");
}

#[test]
fn directories_follow_xdg_then_home() {
    let home = Path::new("/home/u");
    assert_eq!(screenshot_dir(Some("/p"), home), PathBuf::from("/p/Spatil"));
    assert_eq!(screenshot_dir(None, home), PathBuf::from("/home/u/Pictures/Spatil"));
    assert_eq!(screenshot_dir(Some(""), home), PathBuf::from("/home/u/Pictures/Spatil"));
    assert_eq!(bugs_dir(Some("/w/bugs"), Some("/s"), home), PathBuf::from("/w/bugs"));
    assert_eq!(bugs_dir(Some(""), Some("/s"), home), PathBuf::from("/s/spatil/bugs"));
    assert_eq!(bugs_dir(None, Some("/s"), home), PathBuf::from("/s/spatil/bugs"));
    assert_eq!(bugs_dir(None, None, home), PathBuf::from("/home/u/.local/state/spatil/bugs"));
}

#[test]
fn a_taken_name_gets_a_counter() {
    let dir = Path::new("/d");
    let taken = |p: &Path| p == Path::new("/d/a.png") || p == Path::new("/d/a-2.png");
    assert_eq!(unique_path(dir, "a", ".png", taken), PathBuf::from("/d/a-3.png"));
    assert_eq!(unique_path(dir, "b", ".png", taken), PathBuf::from("/d/b.png"));
}

#[test]
fn a_bundle_holds_its_three_files_and_latest_follows_it() {
    let bugs = std::env::temp_dir().join(format!("spatil-bundle-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&bugs);
    let rgba = vec![255u8; 2 * 2 * 4];
    let scene = serde_json::json!({ "scene": {} });
    let first = write_bundle(&bugs, "2026-01-01_00-00-00", 2, 2, &rgba, &scene, "a line\n").unwrap();
    let second = write_bundle(&bugs, "2026-01-01_00-00-00", 2, 2, &rgba, &scene, "a line\n").unwrap();
    assert_ne!(first, second, "the same second gets its own folder");
    for name in ["frame.png", "scene.json", "log.txt"] {
        assert!(second.join(name).is_file(), "{name}");
    }
    assert_eq!(std::fs::read_link(bugs.join("latest")).unwrap(), PathBuf::from(second.file_name().unwrap()));
    std::fs::remove_dir_all(&bugs).unwrap();
}
