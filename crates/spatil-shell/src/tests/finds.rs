use super::*;

fn app(id: &str, name: &str) -> DrawerApp {
    DrawerApp { id: id.into(), name: name.into(), ..DrawerApp::default() }
}

fn window(id: u32, title: &str, app: &str, used: u64) -> DrawerWindow {
    DrawerWindow { id, title: title.into(), app: Some(app.to_lowercase()), app_name: app.into(), workspace: Some("Writing".into()), used: Some(used) }
}

fn live() -> Sources {
    Sources { wifi: Source::Live, sound: Source::Live, battery: Source::Absent, ..Sources::DEMO }
}

fn finds() -> (Finds, Vec<DrawerApp>) {
    let apps = vec![app("zen", "Zen Browser"), app("zed", "Zed"), app("kitty", "kitty")];
    let mut finds = Finds::default();
    finds.put_apps(&apps);
    let windows = vec![window(4, "Trip to Zanzibar", "Zen", 10), window(7, "main.rs", "Zed", 30), window(9, "lib.rs", "Zed", 20)];
    let workspaces = vec![DrawerWorkspace { number: 1, name: "Writing".into(), windows: 3 }, DrawerWorkspace { number: 2, name: "Workspace 2".into(), windows: 0 }];
    assert!(finds.put_open(windows, workspaces, &live(), Now::default()));
    (finds, apps)
}

fn ask(finds: &Finds, text: &str) -> Vec<String> {
    let kinds = KINDS.map(|(_, kind)| kind);
    finds.ask(text, &kinds, true, &TimerRuntime::default()).iter().map(name_of).collect()
}

#[test]
fn a_window_is_found_by_its_title_and_by_its_app() {
    let (finds, _) = finds();
    assert_eq!(ask(&finds, "zanz"), ["window:4"]);
    assert_eq!(ask(&finds, "zed"), ["window:7", "window:9", "app:zed"], "the one you were in last first, then a new one");
}

#[test]
fn workspaces_and_panels_go_by_their_names_and_other_words() {
    let (finds, _) = finds();
    assert_eq!(ask(&finds, "writing"), ["workspace:1"]);
    assert_eq!(ask(&finds, "workspace"), ["workspace:2", "workspace:1"]);
    assert_eq!(ask(&finds, "wifi"), ["panel:Wifi"]);
    assert_eq!(ask(&finds, "wi-fi"), ["panel:Wifi"]);
    assert_eq!(ask(&finds, "volume"), ["panel:Sound"]);
}

#[test]
fn a_panel_with_nothing_behind_it_isnt_offered() {
    let (finds, _) = finds();
    assert!(ask(&finds, "battery").is_empty() && ask(&finds, "calendar").is_empty());
}

#[test]
fn only_the_kinds_asked_for_are_found() {
    let (finds, _) = finds();
    let only = |kinds: &[Kind], text: &str| finds.ask(text, kinds, true, &TimerRuntime::default()).len();
    assert_eq!((only(&[Kind::App], "zed"), only(&[Kind::Panel], "zed"), only(&[], "zed")), (1, 0, 0));
    assert_eq!(only(&[], "timer 5"), 1);
}

#[test]
fn what_you_pick_often_comes_first_among_those_that_fit_as_well() {
    let (mut finds, apps) = finds();
    assert_eq!(ask(&finds, "ze")[3..], ["app:zen", "app:zed"]);
    finds.put_habits(vec![("zed".into(), 3.0)], &apps);
    assert_eq!(ask(&finds, "ze"), ["window:7", "window:9", "app:zed", "window:4", "app:zen"]);
    assert_eq!(ask(&finds, "bro"), ["app:zen"]);
}

#[test]
fn a_timer_comes_first_once_the_word_is_whole() {
    let (mut finds, _) = finds();
    finds.put_apps(&[app("timeshift", "Timeshift")]);
    assert_eq!(ask(&finds, "tim"), ["app:timeshift", "timer"]);
    assert_eq!(ask(&finds, "timer 10")[0], "timer");
}

#[test]
fn a_row_says_what_enter_does() {
    let (finds, apps) = finds();
    let timer = TimerRuntime::default();
    let says = |target: Target| finds.row(&target, &apps, &timer).map(|row| [row.name, row.does, row.kind]);
    let row = |a: &str, b: &str, c: &str| Some([a, b, c].map(String::from));
    assert_eq!(says(Target::Window(4)), row("Trip to Zanzibar", "Go to this window in Writing", "Zen"));
    assert_eq!(says(Target::Workspace(1)), row("Writing", "Go to this workspace", "3 windows"));
    assert_eq!(says(Target::Workspace(2)), row("Workspace 2", "Go to this workspace", "Empty"));
    assert_eq!(says(Target::Panel(Panel::Wifi)), row("Wi-Fi", "Open this panel", "Control centre"));
    assert_eq!(says(Target::App("zed".into())), row("Zed", "New window", ""));
    assert_eq!(says(Target::Window(5)), None);
}

#[test]
fn nothing_is_written_again_while_nothing_changes() {
    let (mut finds, _) = finds();
    let (windows, workspaces) = (finds.windows.clone(), finds.workspaces.clone());
    assert!(!finds.put_open(windows.clone(), workspaces.clone(), &live(), Now::default()));
    assert!(finds.put_open(windows[1..].to_vec(), workspaces, &live(), Now::default()));
    assert!(ask(&finds, "zanz").is_empty());
}

#[test]
fn stop_sharing_is_found_only_while_something_is_shared() {
    let (mut finds, _) = finds();
    assert!(!ask(&finds, "stop sharing").contains(&"stop_sharing".to_string()));
    let (windows, workspaces) = (finds.windows.clone(), finds.workspaces.clone());
    assert!(finds.put_open(windows, workspaces, &live(), Now { sharing: true, ..Now::default() }));
    for typed in ["stop", "stop sharing", "sharing", "share"] {
        assert_eq!(ask(&finds, typed)[0], "stop_sharing", "{typed}");
    }
}

#[test]
fn a_recording_is_started_or_stopped_from_the_box() {
    let (mut finds, _) = finds();
    let live = || Sources { capture: Source::Live, ..live() };
    let (windows, workspaces) = (finds.windows.clone(), finds.workspaces.clone());
    assert!(finds.put_open(windows, workspaces, &live(), Now::default()));
    for typed in ["record", "recording", "video", "record the screen"] {
        assert_eq!(ask(&finds, typed)[0], "record", "{typed}");
    }
    assert_eq!(ask(&finds, "screenshot")[0], "panel:Capture");
    assert!(!ask(&finds, "stop").contains(&"stop_recording".to_string()));
    let (windows, workspaces) = (finds.windows.clone(), finds.workspaces.clone());
    assert!(finds.put_open(windows, workspaces, &live(), Now { recording: true, ..Now::default() }));
    for typed in ["record", "recording", "stop", "stop recording"] {
        assert_eq!(ask(&finds, typed)[0], "stop_recording", "{typed}");
    }
}
