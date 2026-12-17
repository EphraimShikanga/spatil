use super::*;

fn hints(pairs: Vec<(&str, Value<'static>)>) -> HashMap<String, OwnedValue> {
    pairs.into_iter().map(|(k, v)| (k.to_string(), OwnedValue::try_from(v).unwrap())).collect()
}

#[test]
fn ids_reuse_a_live_replaces_id_only() {
    let mut ids = Ids::default();
    assert_eq!(ids.allocate(0), (1, false));
    assert_eq!(ids.allocate(0), (2, false));
    assert_eq!(ids.allocate(1), (1, true), "a live id is replaced in place");
    assert!(ids.release(1));
    assert!(!ids.release(1));
    assert_eq!(ids.allocate(1), (3, false), "a closed id gets a fresh one");
    assert_eq!(ids.allocate(77), (4, false), "an id never handed out gets a fresh one");
}

#[test]
fn ids_skip_zero_and_live_ones_on_wrap() {
    let mut ids = Ids { next: u32::MAX - 1, live: HashSet::from([1]) };
    assert_eq!(ids.allocate(0), (u32::MAX, false));
    assert_eq!(ids.allocate(0), (2, false));
}

#[test]
fn hints_are_read_leniently() {
    let h = parse_hints(&hints(vec![
        ("urgency", Value::U8(2)),
        ("resident", Value::Bool(true)),
        ("transient", Value::I32(1)),
        ("desktop-entry", Value::from("org.gnome.Nautilus.desktop")),
        ("image-path", Value::from("/x.png")),
    ]));
    assert_eq!(h, Hints { urgency: 2, resident: true, transient: true, desktop_entry: Some("org.gnome.Nautilus".into()) });
    assert_eq!(parse_hints(&hints(vec![("urgency", Value::I32(7))])).urgency, 2);
    assert_eq!(parse_hints(&HashMap::new()), Hints::default());
    assert_eq!(parse_hints(&hints(vec![("desktop-entry", Value::from("  "))])).desktop_entry, None);
}

const FIREFOX: &str = "\
[Desktop Entry]
Version=1.0
Name=Firefox
Name[de]=Firefox-Browser
Name[pt_BR]=Navegador Firefox
# Name=Commented
Icon=firefox

[Desktop Action new-window]
Name=New Window
Icon=window-new
";

#[test]
fn desktop_entries_give_name_and_icon() {
    assert_eq!(parse_desktop_entry(FIREFOX, None), DesktopEntry { name: Some("Firefox".into()), icon: Some("firefox".into()) });
    assert_eq!(parse_desktop_entry(FIREFOX, Some("de_DE.UTF-8")).name.as_deref(), Some("Firefox-Browser"));
    assert_eq!(parse_desktop_entry(FIREFOX, Some("pt_BR.UTF-8")).name.as_deref(), Some("Navegador Firefox"));
    assert_eq!(parse_desktop_entry(FIREFOX, Some("C")).name.as_deref(), Some("Firefox"));
    assert_eq!(parse_desktop_entry("[Other]\nName=X", None), DesktopEntry::default());
}

#[test]
fn desktop_files_are_searched_in_xdg_order() {
    let c = desktop_file_candidates("firefox.desktop", Some(Path::new("/home/u/.local/share")), "/usr/local/share:/usr/share");
    assert_eq!(
        c,
        [
            PathBuf::from("/home/u/.local/share/applications/firefox.desktop"),
            PathBuf::from("/usr/local/share/applications/firefox.desktop"),
            PathBuf::from("/usr/share/applications/firefox.desktop"),
        ]
    );
    assert_eq!(desktop_file_candidates("x", None, "").len(), 2, "XDG_DATA_DIRS defaults");
    assert!(desktop_file_candidates("../etc/passwd", None, "").is_empty());
}

#[test]
fn app_name_and_icon_resolution() {
    let entry = DesktopEntry { name: Some("Files".into()), icon: Some("org.gnome.Nautilus".into()) };
    assert_eq!(
        resolve_app("", "", Some("org.gnome.Nautilus"), Some(&entry)),
        ("Files".into(), "org.gnome.nautilus".into(), Some("org.gnome.Nautilus".into()))
    );
    assert_eq!(
        resolve_app("notify-send", "dialog-warning", None, None),
        ("notify-send".into(), "notify-send".into(), Some("dialog-warning".into()))
    );
    assert_eq!(resolve_app("", "", Some("org.example.Chat"), None).0, "Chat");
    assert_eq!(resolve_app(" ", "", None, None).0, "Notification");
    assert_eq!(normalize_icon("file:///tmp/my%20icon.png").as_deref(), Some("/tmp/my icon.png"));
    assert_eq!(normalize_icon("  "), None);
}

#[test]
fn absent_lines() {
    assert_eq!(absent_line(Some("mako")), "Notifications are handled by mako");
    assert_eq!(absent_line(None), "Notifications are unavailable");
}
