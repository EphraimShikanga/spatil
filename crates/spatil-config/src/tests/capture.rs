use super::*;

fn dir(chosen: &str, env: Option<&str>, user_dirs: Option<&str>) -> PathBuf {
    Capture { pictures: chosen.into(), ..Capture::default() }.pictures_dir(env, user_dirs, Path::new("/home/u"))
}

#[test]
fn pictures_go_where_you_say_else_where_the_system_keeps_them() {
    let german = "# a comment\nXDG_MUSIC_DIR=\"$HOME/Musik\"\nXDG_PICTURES_DIR=\"$HOME/Bilder\"\n";
    assert_eq!(dir("", None, None), PathBuf::from("/home/u/Pictures/Spatil"));
    assert_eq!(dir("", None, Some(german)), PathBuf::from("/home/u/Bilder/Spatil"));
    assert_eq!(dir("", Some("/p"), Some(german)), PathBuf::from("/p/Spatil"));
    assert_eq!(dir("", Some(""), Some(german)), PathBuf::from("/home/u/Bilder/Spatil"));
    assert_eq!(dir("~/shots", Some("/p"), Some(german)), PathBuf::from("/home/u/shots"));
    assert_eq!(dir("/mnt/shots", None, None), PathBuf::from("/mnt/shots"));
}

#[test]
fn a_pictures_folder_that_is_the_home_folder_is_none() {
    for text in ["XDG_PICTURES_DIR=\"$HOME/\"", "XDG_PICTURES_DIR=\"$HOME\"", "XDG_PICTURES_DIR=\"\"", "XDG_PICTURES_DIR"] {
        assert_eq!(dir("", None, Some(text)), PathBuf::from("/home/u/Pictures/Spatil"), "{text}");
    }
    assert_eq!(dir("", None, Some("XDG_PICTURES_DIR=\"/data/pics\"")), PathBuf::from("/data/pics/Spatil"));
}

#[test]
fn a_new_panel_takes_a_window_at_once_and_copies_it() {
    let state: CaptureState = toml::from_str("").unwrap();
    assert_eq!(state, CaptureState::default());
    assert!(state.clipboard && !state.cursor && state.delay_s == 0);
    let saved = CaptureState { target: "area".into(), area: Some([1, 2, 3, 4]), ..state };
    assert_eq!(toml::from_str::<CaptureState>(&toml::to_string(&saved).unwrap()).unwrap(), saved);
}

#[test]
fn messages_wait_and_every_share_is_asked_about_unless_you_say_otherwise() {
    let (untouched, changed): (Capture, Capture) = (toml::from_str("").unwrap(), toml::from_str("hold_messages = false\nshare_again = true").unwrap());
    assert!(untouched.hold_messages && !untouched.share_again);
    assert!(!changed.hold_messages && changed.share_again);
}
