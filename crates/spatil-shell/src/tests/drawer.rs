use super::*;
use crate::flight::{CLOSES, CROSSES, GATHERS, HALFWAY};

const OPENS_S: f32 = 0.62;
const SCREEN: [f32; 4] = [0.0, 0.0, 1920.0, 1080.0];

fn orb_at(x: f32, y: f32) -> Tucked {
    Tucked::whole([x, y, 56.0, 56.0])
}

fn theme(fades: bool) -> Theme {
    Theme { drawer_s: OPENS_S, still: false, fades, ..Theme::from_config(&spatil_config::SpatilConfig::default()) }
}

fn pose(clock: f32, leaves: f32, home: Tucked, zone: [f32; 4], list: f32, crossing: Option<Crossing>) -> Pose {
    flight::pose(clock, leaves, home, stand(zone), list, crossing, false)
}

fn faded(clock: f32, home: Tucked, zone: [f32; 4], list: f32) -> Pose {
    flight::pose(clock, 0.0, home, stand(zone), list, None, true)
}

#[test]
fn with_less_motion_nothing_flies() {
    let home = orb_at(20.0, 20.0);
    let there = pose(1.0, 0.0, home, SCREEN, LIST, None);
    let mut last = 0.0;
    for step in 0..=20 {
        let now = faded(step as f32 / 20.0, home, SCREEN, LIST);
        assert!(now.orb.rect == home.rect || now.orb.rect == there.orb.rect, "in one place or the other");
        assert_eq!((now.card, now.radius), (there.card, there.radius), "the drawer is where it belongs from the start");
        assert!(now.shown >= last && now.text == now.shown);
        last = now.shown;
    }
    assert_eq!(faded(0.0, home, SCREEN, LIST).orb, home);
    assert_eq!(faded(1.0, home, SCREEN, LIST), there);
    let gone = |clock: f32| faded(clock, home, SCREEN, LIST).orb.opacity;
    assert!(gone(HALFWAY - 0.01) < 0.05 && gone(HALFWAY) < 0.05, "it changes places unseen");
}

#[test]
fn with_less_motion_a_small_orb_does_not_grow_first() {
    let mut drawer = DrawerRuntime { open: true, ..Default::default() };
    drawer.tick(OPENS_S * 0.4, &theme(true), SCREEN, false);
    assert_eq!(drawer.gathered(), 0.0);
    drawer.tick(OPENS_S * 0.2, &theme(true), SCREEN, false);
    assert_eq!(drawer.gathered(), 1.0);
}

#[test]
fn it_starts_as_the_orb_and_ends_in_one_place_from_every_corner() {
    let corners = [orb_at(20.0, 20.0), orb_at(1844.0, 20.0), orb_at(20.0, 1004.0), orb_at(1844.0, 1004.0)];
    for home in corners {
        let start = pose(0.0, 0.0, home, SCREEN, LIST, None);
        assert_eq!((start.orb, start.shown, start.fly), (home, 0.0, 0.0));
        let end = pose(1.0, 0.0, home, SCREEN, LIST, None);
        assert_eq!(end.card, open_rect(SCREEN));
        assert_eq!(end.orb.rect, pose(1.0, GATHERS, corners[0], SCREEN, LIST, None).orb.rect);
    }
}

#[test]
fn it_stays_on_a_small_screen() {
    for screen in [SCREEN, [0.0, 0.0, 800.0, 400.0], [100.0, 30.0, 360.0, 240.0]] {
        let [x, y, w, h] = open_rect(screen);
        assert!(x >= screen[0] && x + w <= screen[0] + screen[2], "{screen:?}");
        assert!(y >= screen[1] && y + h <= screen[1] + screen[3], "{screen:?}: {y} {h}");
    }
}

#[test]
fn a_change_of_mind_turns_it_round_from_where_it_is() {
    let mut drawer = DrawerRuntime { open: true, ..Default::default() };
    drawer.tick(OPENS_S / 2.0, &theme(false), SCREEN, false);
    assert!((drawer.clock - 0.5).abs() < 1e-3);
    drawer.open = false;
    drawer.tick(OPENS_S * CLOSES / 4.0, &theme(false), SCREEN, false);
    assert!((drawer.clock - 0.25).abs() < 1e-3 && drawer.out());
    drawer.tick(OPENS_S * CLOSES, &theme(false), SCREEN, false);
    assert!(!drawer.out());
}

#[test]
fn six_apps_to_a_row_and_no_pinned_row_without_any() {
    let apps = (0..13).map(|i| DrawerApp { id: i.to_string(), ..Default::default() }).collect();
    let mut drawer = DrawerRuntime { apps, ..Default::default() };
    let (items, _) = drawer.items(WIDTH);
    assert_eq!(items[0].0, Item::Heading("All apps"));
    assert!(items[1..7].iter().all(|(_, r)| r[1] == items[1].1[1]) && items[7].1[1] > items[1].1[1]);
    drawer.pinned = vec![4];
    assert_eq!(drawer.items(WIDTH).0[0].0, Item::Heading("Pinned"));
}

#[test]
fn a_small_orb_is_whole_before_it_leaves_its_corner() {
    let home = orb_at(20.0, 20.0);
    let mut drawer = DrawerRuntime { open: true, ..Default::default() };
    drawer.tick(OPENS_S * GATHERS, &theme(false), SCREEN, false);
    assert_eq!(drawer.gathered(), 1.0);
    assert_eq!(pose(GATHERS, GATHERS, home, SCREEN, LIST, None).orb.rect, home.rect);
}

#[test]
fn only_the_bottom_edge_follows_what_was_found() {
    let apps = (0..40).map(|i| DrawerApp { id: i.to_string(), ..Default::default() }).collect();
    let mut drawer = DrawerRuntime { apps, open: true, clock: 1.0, list: LIST, ..Default::default() };
    drawer.input.insert("ze");
    drawer.found = [3, 9].map(|i: u32| Target::App(i.to_string())).to_vec();
    drawer.tick(0.016, &theme(false), SCREEN, false);
    let two_rows = GAP * 3.0 + ROW * 2.0;
    assert!(drawer.list < LIST && drawer.list > two_rows, "it glides: {}", drawer.list);
    let full = pose(1.0, 0.0, orb_at(20.0, 20.0), SCREEN, LIST, None);
    let now = pose(1.0, 0.0, orb_at(20.0, 20.0), SCREEN, drawer.list, None);
    assert_eq!((now.orb, &now.card[..3]), (full.orb, &full.card[..3]));
    (0..60).for_each(|_| { let _ = drawer.tick(0.016, &theme(false), SCREEN, false); });
    assert_eq!(drawer.list, two_rows);
}

fn shell(apps: &[&str]) -> Shell {
    let mut config = spatil_config::SpatilConfig::default();
    config.animation.enabled = false;
    let mut shell = Shell::new(&config);
    shell.zone = crate::geom::Rect::new(0, 0, 1920, 1080);
    shell.pointer = Point { x: 960.0, y: 1000.0 };
    shell.set_apps(apps.iter().map(|name| DrawerApp { id: name.to_lowercase(), name: name.to_string(), ..Default::default() }).collect());
    shell.open_drawer(None);
    let _ = shell.tick_orb(16.0);
    shell
}

fn chosen(shell: &Shell) -> Option<String> {
    shell.drawer.app_at(shell.drawer.chosen?).map(|app| app.name.clone())
}

fn opened(shell: &mut Shell) -> Vec<String> {
    let ids = std::mem::take(&mut shell.requests).into_iter().filter_map(|r| if let Request::OpenApp { id, .. } = r { Some(id) } else { None });
    ids.collect()
}

fn middle_of(shell: &Shell, at: (Shelf, usize)) -> Point {
    let [x, y, w, h] = shell.app_rect(at).unwrap();
    Point { x: (x + w * 0.5) as f64, y: (y + h * 0.5) as f64 }
}

const LETTERS: [&str; 14] = ["Aa", "Bb", "Cc", "Dd", "Ee", "Ff", "Gg", "Hh", "Ii", "Jj", "Kk", "Ll", "Mm", "Zen Mm"];

#[test]
fn enter_opens_the_first_that_was_found() {
    let mut shell = shell(&LETTERS);
    shell.drawer_key(DrawerKey::Enter);
    assert!(shell.drawer.is_open() && opened(&mut shell).is_empty(), "nothing is chosen yet");
    shell.drawer_text("m");
    assert_eq!(chosen(&shell).as_deref(), Some("Mm"));
    shell.drawer_key(DrawerKey::Down);
    assert_eq!(chosen(&shell).as_deref(), Some("Zen Mm"));
    shell.drawer_key(DrawerKey::Down);
    shell.drawer_key(DrawerKey::Enter);
    assert_eq!(opened(&mut shell), ["zen mm"]);
    assert!(!shell.drawer.is_open());
    let _ = shell.tick_orb(16.0);
    assert!(shell.drawer.input.text.is_empty() && shell.drawer.found.is_empty(), "what was typed is forgotten");
}

#[test]
fn nothing_found_opens_nothing_and_the_way_back_shows_every_app() {
    let mut shell = shell(&LETTERS);
    shell.drawer_text("  ");
    assert!(shell.drawer.input.text.is_empty());
    shell.drawer_text("qq");
    shell.drawer_key(DrawerKey::Enter);
    assert!(shell.drawer.is_open() && opened(&mut shell).is_empty());
    assert_eq!(shell.drawer.items(WIDTH).0[0].0, Item::Nothing);
    shell.drawer_key(DrawerKey::Backspace);
    shell.drawer_key(DrawerKey::Backspace);
    assert_eq!((chosen(&shell), shell.drawer.places(WIDTH).len()), (None, LETTERS.len()));
}

#[test]
fn arrows_go_through_the_grid_and_the_pinned_row() {
    let mut shell = shell(&LETTERS);
    shell.set_pins(vec!["cc".into(), "gone".into(), "dd".into()]);
    let go = |shell: &mut Shell, key| {
        shell.drawer_key(key);
        chosen(shell).unwrap()
    };
    assert_eq!(go(&mut shell, DrawerKey::Down), "Cc");
    assert_eq!(go(&mut shell, DrawerKey::Right), "Dd");
    assert_eq!(go(&mut shell, DrawerKey::Down), "Bb", "the one under it");
    assert_eq!(go(&mut shell, DrawerKey::Down), "Hh");
    assert_eq!(go(&mut shell, DrawerKey::Down), "Zen Mm");
    assert_eq!(go(&mut shell, DrawerKey::Down), "Zen Mm");
    assert_eq!(go(&mut shell, DrawerKey::Up), "Hh");
    assert_eq!(go(&mut shell, DrawerKey::Previous), "Gg");
    assert_eq!(go(&mut shell, DrawerKey::Home), "Cc");
    assert_eq!(go(&mut shell, DrawerKey::End), "Zen Mm");
}

#[test]
fn the_choice_stays_in_sight() {
    let names: Vec<String> = (0..80).map(|i| format!("App {i:02}")).collect();
    let mut shell = shell(&names.iter().map(String::as_str).collect::<Vec<_>>());
    for key in [DrawerKey::Down; 10].into_iter().chain([DrawerKey::Up; 6]).chain([DrawerKey::End, DrawerKey::Home]) {
        shell.drawer_key(key);
        let _ = shell.tick_orb(16.0);
        let rect = shell.app_rect(shell.drawer.chosen.unwrap()).expect("in sight");
        let card = shell.drawer.pose.unwrap().card;
        assert!(rect[1] >= card[1] + BOX && rect[1] + rect[3] <= card[1] + card[3], "{rect:?}");
    }
    assert_eq!(shell.drawer.scroll, 0.0, "the first row shows its heading");
    shell.drawer_key(DrawerKey::PageDown);
    let _ = shell.tick_orb(16.0);
    assert!(shell.drawer.scroll > 300.0);
    shell.drawer_scroll(-100.0, 0.0);
    let _ = shell.tick_orb(16.0);
    assert_eq!(shell.drawer.scroll, 0.0);
}

#[test]
fn a_still_mouse_chooses_nothing_until_it_moves() {
    let mut shell = shell(&LETTERS);
    let over = middle_of(&shell, (Shelf::All, 4));
    shell.pointer = over;
    shell.drawer_key(DrawerKey::Down);
    shell.pointer_hover(Point { x: over.x + 2.0, ..over });
    assert_eq!(chosen(&shell).as_deref(), Some("Aa"));
    shell.pointer_hover(Point { x: over.x + 6.0, ..over });
    assert_eq!(chosen(&shell).as_deref(), Some("Ee"));
}

#[test]
fn a_click_opens_an_app_and_one_outside_closes() {
    let mut shell = shell(&LETTERS);
    let over = middle_of(&shell, (Shelf::All, 4));
    shell.drawer_press(over, false, false);
    assert!(shell.drawer.is_open(), "it opens as the button comes up");
    shell.drawer_release(over);
    assert_eq!(opened(&mut shell), ["ee"]);
    shell.open_drawer(None);
    let _ = shell.tick_orb(16.0);
    shell.drawer_press(Point { x: 5.0, y: 500.0 }, false, false);
    assert!(!shell.drawer.is_open() && opened(&mut shell).is_empty());
}

#[test]
fn a_finger_that_drags_scrolls_and_opens_nothing() {
    let names: Vec<String> = (0..80).map(|i| format!("App {i:02}")).collect();
    let mut shell = shell(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let over = middle_of(&shell, (Shelf::All, 14));
    shell.drawer_press(over, false, true);
    let up = Point { y: over.y - 120.0, ..over };
    shell.pointer_hover(up);
    assert_eq!(shell.drawer.scroll, 120.0);
    shell.drawer_release(up);
    assert!(shell.drawer.is_open() && opened(&mut shell).is_empty());
}

#[test]
fn a_right_click_or_a_held_finger_pins_and_unpins() {
    let mut shell = shell(&LETTERS);
    let over = middle_of(&shell, (Shelf::All, 1));
    shell.drawer_press(over, true, false);
    assert_eq!(shell.menu.open.as_ref().unwrap().root.children[0].label, "Pin");
    shell.menu_activate(0);
    assert_eq!(shell.requests.pop(), Some(Request::Pins(vec!["bb".into()])));
    let _ = shell.tick_orb(16.0);
    let pinned = middle_of(&shell, (Shelf::Pinned, 0));
    shell.drawer_press(pinned, false, true);
    shell.now_ms += 600.0;
    let _ = shell.tick_orb(16.0);
    assert_eq!(shell.menu.open.as_ref().unwrap().root.children[0].label, "Unpin");
    shell.menu_activate(0);
    assert_eq!(shell.requests.pop(), Some(Request::Pins(vec![])));
    assert!(shell.drawer.is_open());
}

#[test]
fn the_choice_follows_its_app_when_the_apps_change() {
    let mut shell = shell(&LETTERS);
    shell.drawer_key(DrawerKey::Down);
    shell.drawer_key(DrawerKey::Right);
    assert_eq!(chosen(&shell).as_deref(), Some("Bb"));
    let apps = ["A new one", "Another", "Bb"].map(|name| DrawerApp { id: name.to_lowercase(), name: name.into(), ..Default::default() });
    shell.set_apps(apps.to_vec());
    assert_eq!(chosen(&shell).as_deref(), Some("Bb"));
    shell.set_apps(vec![]);
    assert_eq!(chosen(&shell), None);
}

#[test]
fn locking_leaves_nothing_of_it() {
    let mut shell = shell(&LETTERS);
    shell.drawer_text("secret");
    shell.drop_drawer();
    assert!(!shell.drawer.out() && shell.drawer.input.text.is_empty());
    assert!(!shell.drawer_report().to_string().contains("secret"));
}

#[test]
fn on_another_monitor_it_leaves_over_one_edge_and_comes_in_over_the_other() {
    let way = Crossing { out: [1960.0, 500.0], into: [-40.0, 480.0] };
    let home = orb_at(1844.0, 1004.0);
    let at = |clock: f32| pose(clock, 0.0, home, SCREEN, LIST, Some(way)).orb.rect;
    let middle = |r: [f32; 4]| [r[0] + r[2] * 0.5, r[1] + r[3] * 0.5];
    assert_eq!(at(0.0), home.rect);
    assert!((middle(at(CROSSES - 1e-4))[0] - way.out[0]).abs() < 1.0);
    assert!((middle(at(CROSSES))[0] - way.into[0]).abs() < 1.0);
    assert_eq!(pose(1.0, 0.0, home, SCREEN, LIST, Some(way)).card, open_rect(SCREEN));
}

fn windows(titles: &[(u32, &str)]) -> Vec<DrawerWindow> {
    titles.iter().map(|(id, title)| DrawerWindow { id: *id, title: title.to_string(), app_name: "Zed".into(), ..Default::default() }).collect()
}

fn picked(shell: &mut Shell) -> Option<Target> {
    shell.drawer.target_at(shell.drawer.chosen?)
}

#[test]
fn enter_goes_to_a_window_a_workspace_or_a_panel() {
    let mut shell = shell(&LETTERS);
    shell.sources.wifi = crate::sample::Source::Live;
    shell.set_open(windows(&[(12, "Notes")]), vec![DrawerWorkspace { number: 3, name: "Music".into(), windows: 0 }]);
    for (text, request) in [
        ("notes", Request::GoToWindow(12)),
        ("music", Request::GoToWorkspace(3)),
        ("wifi", Request::OpenPanel(crate::card::Panel::Wifi)),
    ] {
        shell.open_drawer(None);
        shell.requests.clear();
        shell.drawer_text(text);
        shell.drawer_key(DrawerKey::Enter);
        assert_eq!((shell.requests.pop(), shell.drawer.is_open()), (Some(request), false));
    }
}

#[test]
fn the_list_follows_windows_that_open_and_close() {
    let mut shell = shell(&LETTERS);
    shell.set_open(windows(&[(1, "Notes one"), (2, "Notes two")]), vec![]);
    shell.drawer_text("notes");
    shell.drawer_key(DrawerKey::Down);
    assert_eq!(picked(&mut shell), Some(Target::Window(2)));
    shell.set_open(windows(&[(5, "Notes new"), (1, "Notes one"), (2, "Notes two")]), vec![]);
    assert_eq!((picked(&mut shell), shell.drawer.found.len()), (Some(Target::Window(2)), 3), "the choice stays on its window");
    shell.set_open(windows(&[(1, "Notes one")]), vec![]);
    assert_eq!((picked(&mut shell), shell.drawer.found.len()), (Some(Target::Window(1)), 1));
    shell.set_open(vec![], vec![]);
    assert_eq!(picked(&mut shell), None);
}

#[test]
fn only_an_app_has_a_menu() {
    let mut shell = shell(&LETTERS);
    shell.set_open(windows(&[(1, "Mm notes")]), vec![]);
    shell.drawer_text("mm n");
    let _ = shell.tick_orb(16.0);
    shell.drawer_press(middle_of(&shell, (Shelf::Found, 0)), true, false);
    assert!(shell.menu.open.is_none() && shell.drawer.is_open());
}

#[test]
fn a_timer_is_started_and_stopped_by_typing() {
    let mut shell = shell(&LETTERS);
    shell.drawer_text("tim");
    shell.drawer_key(DrawerKey::Enter);
    assert_eq!((shell.drawer.input.text.as_str(), shell.drawer.is_open()), ("timer ", true), "it types the word");
    shell.drawer_key(DrawerKey::Enter);
    assert!(shell.drawer.is_open() && !shell.timer.is_running());
    shell.drawer_text("10");
    shell.drawer_key(DrawerKey::Enter);
    assert!(shell.timer.is_running() && !shell.drawer.is_open());
    shell.open_drawer(None);
    shell.drawer_text("timer");
    shell.drawer_key(DrawerKey::Enter);
    assert!(!shell.timer.is_running());
}

#[test]
fn a_typing_mistake_is_forgiven_unless_told_not_to() {
    let mut shell = shell(&["Firefox", "Files"]);
    shell.drawer_text("fierfox");
    assert_eq!(chosen(&shell).as_deref(), Some("Firefox"));
    shell.theme.forgive_typos = false;
    let _ = shell.tick_orb(16.0);
    shell.drawer_key(DrawerKey::Backspace);
    assert_eq!(chosen(&shell), None);
}
