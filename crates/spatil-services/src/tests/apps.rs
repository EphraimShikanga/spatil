use super::*;

const FIREFOX: &str = "\
[Desktop Entry]
Version=1.0
Type=Application
Name=Firefox
Name[de]=Firefox-Browser
Name[pt_BR]=Navegador Firefox
GenericName=Web Browser
GenericName[de]=Webbrowser
Keywords=web;internet\\;www;
Keywords[de]=netz;
# Name=Commented
Icon=firefox
Exec=/usr/lib/firefox/firefox %u
StartupWMClass=firefox

[Desktop Action new-window]
Name=New Window
Icon=window-new
Exec=other
";

/// A folder of desktop files that goes away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("spatil-apps-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn with(self, file: &str, lines: &str) -> Self {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("[Desktop Entry]\nType=Application\n{lines}\n")).unwrap();
        self
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn names(folders: &[&Folder]) -> Vec<String> {
    let folders: Vec<PathBuf> = folders.iter().map(|f| f.0.clone()).collect();
    read(&folders, None, |program| program != "missing").into_iter().map(|app| app.name).collect()
}

fn run(exec: &str) -> Option<Vec<String>> {
    command(exec, "My App", Some("my-icon"), Path::new("/apps/my.desktop"))
}

fn argv(parts: &[&str]) -> Option<Vec<String>> {
    Some(parts.iter().map(|p| p.to_string()).collect())
}

#[test]
fn a_desktop_file_is_read_in_the_users_language() {
    let plain = parse(FIREFOX, None);
    assert_eq!((plain.name.as_deref(), plain.icon.as_deref()), (Some("Firefox"), Some("firefox")));
    assert_eq!((plain.generic.as_deref(), plain.wm_class.as_deref()), (Some("Web Browser"), Some("firefox")));
    assert_eq!(plain.keywords, ["web", "internet;www"]);
    let german = parse(FIREFOX, Some("de_DE.UTF-8"));
    assert_eq!((german.name.as_deref(), german.generic.as_deref()), (Some("Firefox-Browser"), Some("Webbrowser")));
    assert_eq!(german.keywords, ["netz"]);
    assert_eq!(parse(FIREFOX, Some("pt_BR.UTF-8")).name.as_deref(), Some("Navegador Firefox"));
    assert_eq!(parse(FIREFOX, Some("pt_PT")).name.as_deref(), Some("Firefox"));
    assert_eq!(parse(FIREFOX, Some("C")).name.as_deref(), Some("Firefox"));
    assert_eq!(parse("[Other]\nName=X", None), Entry::default());
}

#[test]
fn the_nearest_language_wins_wherever_it_stands() {
    assert_eq!(languages(Some("sr_YU.UTF-8@Latn")), ["sr_YU@Latn", "sr_YU", "sr@Latn", "sr"]);
    let text = "[Desktop Entry]\nName[sr]=c\nName[sr_YU]=b\nName=d\nName[xx]=e\n";
    assert_eq!(parse(text, Some("sr_YU")).name.as_deref(), Some("b"));
    assert_eq!(parse(text, Some("sr_RS@Latn")).name.as_deref(), Some("c"));
}

#[test]
fn a_name_is_one_printable_line_of_a_sensible_length() {
    let text = format!("[Desktop Entry]\nName=Bad\\n\u{7}\u{1b}[31mName{}\n", "x".repeat(5000));
    let name = parse(&text, None).name.unwrap();
    assert!(name.starts_with("Bad [31mName") && name.chars().count() <= LONGEST_NAME, "{name:?}");
}

#[test]
fn folders_are_searched_in_xdg_order() {
    assert_eq!(
        folders(Some(Path::new("/home/u/.local/share")), "/usr/local/share:/usr/share:/usr/share"),
        ["/home/u/.local/share/applications", "/usr/local/share/applications", "/usr/share/applications"].map(PathBuf::from)
    );
    assert_eq!(folders(None, "").len(), 2, "XDG_DATA_DIRS has a default");
    let folders = folders(None, "/a:/b");
    assert_eq!(candidates("firefox.desktop", &folders), ["/a/applications/firefox.desktop", "/b/applications/firefox.desktop"].map(PathBuf::from));
    assert!(candidates("../etc/passwd", &folders).is_empty());
}

#[test]
fn the_first_file_with_an_id_counts_also_to_hide_an_app() {
    let own = Folder::new("own").with("zen.desktop", "Name=My Zen\nExec=zen").with("vim.desktop", "Name=Vim\nExec=vim\nHidden=true");
    let system = Folder::new("system")
        .with("zen.desktop", "Name=Zen\nExec=zen")
        .with("vim.desktop", "Name=Vim\nExec=vim")
        .with("kde/okular.desktop", "Name=okular\nExec=okular")
        .with("Ark.desktop", "Name=Ark\nExec=ark");
    assert_eq!(names(&[&own, &system]), ["Ark", "My Zen", "okular"]);
    let folders = [system.0.clone()];
    assert!(read(&folders, None, |_| true).iter().any(|app| app.id == "kde-okular"));
}

#[test]
fn what_isnt_for_here_is_left_out() {
    let apps = Folder::new("left-out")
        .with("a.desktop", "Name=Shown\nExec=a\nOnlyShowIn=GNOME;Spatil;")
        .with("b.desktop", "Name=Elsewhere\nExec=b\nOnlyShowIn=GNOME;")
        .with("c.desktop", "Name=Not here\nExec=c\nNotShowIn=spatil;")
        .with("d.desktop", "Name=No display\nExec=d\nNoDisplay=true")
        .with("e.desktop", "Name=Uninstalled\nExec=e\nTryExec=missing")
        .with("f.desktop", "Name=Installed\nExec=f\nTryExec=f")
        .with("g.desktop", "Name=A link\nType=Link\nURL=https://example.org")
        .with("h.desktop", "Name=No command")
        .with("i.desktop", "Exec=no-name");
    assert_eq!(names(&[&apps]), ["Installed", "Shown"]);
}

#[test]
fn a_broken_file_never_hides_the_rest() {
    let apps = Folder::new("broken").with("good.desktop", "Name=Good\nExec=good").with("quote.desktop", "Name=Open quote\nExec=sh \"never ends");
    std::fs::write(apps.0.join("bytes.desktop"), [0xff, 0xfe, 0, b'[', 0x80]).unwrap();
    std::fs::write(apps.0.join("huge.desktop"), vec![b'x'; LARGEST as usize + 10]).unwrap();
    std::fs::create_dir_all(apps.0.join("folder.desktop")).unwrap();
    std::os::unix::fs::symlink(&apps.0, apps.0.join("loop")).unwrap();
    std::os::unix::fs::symlink("/nowhere", apps.0.join("gone.desktop")).unwrap();
    assert!(names(&[&apps]).iter().all(|name| name == "Good"));
    assert!(names(&[&apps, &Folder(PathBuf::from("/nowhere/at/all"))]).contains(&"Good".to_string()));
}

#[test]
fn a_command_is_split_by_the_rules_and_not_by_a_shell() {
    assert_eq!(run("zen"), argv(&["zen"]));
    assert_eq!(run("  zen   --new-window\t-x "), argv(&["zen", "--new-window", "-x"]));
    assert_eq!(run(r#""/opt/My App/run" "a \"b\" \$HOME \`id\` \\" c"#), argv(&["/opt/My App/run", "a \"b\" $HOME `id` \\", "c"]));
    assert_eq!(run("sh -c $(reboot);reboot&&x|y>z"), argv(&["sh", "-c", "$(reboot);reboot&&x|y>z"]));
    assert_eq!(run(r#"app "" b"#), argv(&["app", "", "b"]));
    assert_eq!(run(r#"app "never ends"#), None);
    assert_eq!(run(""), None);
    assert_eq!(run("   "), None);
    assert_eq!(run("\"\" x"), None);
    assert_eq!(run(&"x".repeat(LONGEST_COMMAND + 1)), None);
}

#[test]
fn every_percent_code_is_filled_in_or_left_out() {
    for code in ["%f", "%F", "%u", "%U", "%d", "%D", "%n", "%N", "%v", "%m"] {
        assert_eq!(run(&format!("app {code} last")), argv(&["app", "last"]), "{code}");
    }
    assert_eq!(run("app %i"), argv(&["app", "--icon", "my-icon"]));
    assert_eq!(command("app %i", "My App", None, Path::new("/x")), argv(&["app"]));
    assert_eq!(run("app %c --name=%c"), argv(&["app", "My App", "--name=My App"]));
    assert_eq!(run("app %k"), argv(&["app", "/apps/my.desktop"]));
    assert_eq!(run("app 100%% --url=%u"), argv(&["app", "100%", "--url="]));
    assert_eq!(run("app %"), argv(&["app"]));
    assert_eq!(run("app \"%u\""), argv(&["app"]));
}

#[test]
fn escapes_in_the_file_come_before_the_quotes_of_the_command() {
    let entry = parse("[Desktop Entry]\nExec=\"a\\\\\\\\b\" c\\sd\n", None);
    assert_eq!(entry.exec.as_deref(), Some("\"a\\\\b\" c d"));
    assert_eq!(run(&entry.exec.unwrap()), argv(&["a\\b", "c", "d"]));
}

#[test]
fn an_app_for_the_terminal_gets_one() {
    let vim = argv(&["nvim", "x"]).unwrap();
    let with = |own: Option<&str>, there: &[&str]| in_terminal(&vim, own, |program| there.contains(&program));
    assert_eq!(with(Some("foot"), &["xdg-terminal-exec", "foot"]), argv(&["xdg-terminal-exec", "nvim", "x"]));
    assert_eq!(with(Some("/opt/wezterm"), &["/opt/wezterm", "kitty"]), argv(&["/opt/wezterm", "start", "--", "nvim", "x"]));
    assert_eq!(with(Some("mine"), &["mine", "kitty"]), argv(&["mine", "-e", "nvim", "x"]));
    assert_eq!(with(Some("gone"), &["konsole", "kitty"]), argv(&["kitty", "nvim", "x"]));
    assert_eq!(with(None, &["alacritty"]), argv(&["alacritty", "-e", "nvim", "x"]));
    assert_eq!(with(None, &[]), None);
}

#[test]
fn a_window_is_known_by_its_apps_id_or_class() {
    let app = App { id: "org.kde.dolphin".into(), wm_class: Some("Dolphin".into()), ..Default::default() };
    assert!(app.is_called("org.kde.dolphin") && app.is_called("dolphin"));
    assert!(!app.is_called("") && !app.is_called("konsole"));
}
