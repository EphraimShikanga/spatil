use super::*;
use spatil_config::SpatilConfig;

fn app(name: &str, is: AppIs) -> ClosingApp {
    ClosingApp { name: name.into(), is }
}

fn closing(how: SessionAction, apps: &[(&str, AppIs)]) -> Closing {
    Closing { how, apps: apps.iter().map(|(name, is)| app(name, *is)).collect(), holds: Vec::new(), saves: false }
}

fn said(words: &Words) -> (String, String, Vec<String>) {
    (words.title.clone(), words.under.clone(), words.buttons.iter().map(|(_, label)| label.clone()).collect())
}

fn shell() -> Shell {
    let mut config = SpatilConfig::default();
    config.animation.enabled = false;
    let mut shell = Shell::new(&config);
    shell.zone = crate::geom::Rect::new(0, 0, 1920, 1080);
    shell
}

fn strings(all: &[&str]) -> Vec<String> {
    all.iter().map(|one| one.to_string()).collect()
}

use AppIs::*;
use SessionAction::*;

#[test]
fn it_says_who_is_awaited() {
    let two = closing(ShutDown, &[("Kitty", Closed), ("Writer", Asked), ("Zen Browser", Asked)]);
    assert_eq!(said(&words(&two, false)), ("Shutting down…".into(), "Waiting for Writer and Zen Browser to close".into(), strings(&["Cancel"])));
    let one = closing(Restart, &[("Writer", Asked)]);
    assert_eq!(said(&words(&one, false)).1, "Waiting for Writer to close");
    let many = closing(LogOut, &[("A", Asked), ("B", Asked), ("C", Asked)]);
    assert_eq!(said(&words(&many, false)).1, "Waiting for 3 apps to close");
    let same = closing(LogOut, &[("Kitty", Asked), ("Kitty", Asked)]);
    assert_eq!(said(&words(&same, false)).1, "Waiting for 2 apps to close");
}

#[test]
fn one_that_stays_may_have_unsaved_work_and_a_frozen_one_isnt_said_to() {
    let one = words(&closing(ShutDown, &[("Writer", Stays), ("Kitty", Asked)]), false);
    assert_eq!(said(&one), ("Writer is still open".into(), "It may have unsaved work.".into(), strings(&["Cancel", "Shut down anyway", "Go to it"])));
    assert!(one.rows.is_empty());
    let frozen = words(&closing(LogOut, &[("Zen Browser", Frozen)]), false);
    assert_eq!(said(&frozen), ("Zen Browser is still open".into(), "It isn't responding.".into(), strings(&["Cancel", "Log out anyway", "Go to it"])));
}

#[test]
fn several_are_all_named_and_the_first_is_where_you_go() {
    let several = words(&closing(Restart, &[("Writer", Stays), ("Zen Browser", Frozen), ("Kitty", Stays), ("Kitty", Stays)]), false);
    assert_eq!(said(&several), ("4 apps are still open".into(), "The computer waits until you choose.".into(), strings(&["Cancel", "Restart anyway", "Go to Writer"])));
    let rows: Vec<(&str, &str)> = several.rows.iter().map(|row| (&*row.name, &*row.what)).collect();
    assert_eq!(rows, [("Writer", "May have unsaved work"), ("Zen Browser", "Isn't responding"), ("Kitty (2)", "May have unsaved work")]);
}

#[test]
fn with_less_motion_it_is_a_list() {
    let list = words(&closing(ShutDown, &[("Kitty", Closed), ("Writer", Asked), ("Zen Browser", Asked)]), true);
    assert_eq!(list.under, "Waiting for 2 apps to close");
    let rows: Vec<(&str, &str)> = list.rows.iter().map(|row| (&*row.name, &*row.what)).collect();
    assert_eq!(rows, [("Kitty", "Closed"), ("Writer", "Still open"), ("Zen Browser", "Still open")]);
}

#[test]
fn what_else_holds_it_back_has_its_name_and_its_reason() {
    let mut held = closing(ShutDown, &[("Writer", Closed)]);
    held.holds = vec![("Packagekit".into(), "Installing updates".into())];
    let words = words(&held, false);
    assert_eq!(said(&words), ("Shutting down has to wait".into(), "Every app is closed.".into(), strings(&["Cancel", "Shut down anyway"])));
    assert_eq!((&*words.rows[0].name, &*words.rows[0].what), ("Packagekit", "Installing updates"));
}

#[test]
fn a_recording_is_finished_first_and_says_so() {
    let mut saves = closing(ShutDown, &[]);
    saves.saves = true;
    assert_eq!(words(&saves, false).under, "Finishing the recording");
}

#[test]
fn enter_takes_the_first_choice_only_once_you_could_have_read_it() {
    let mut shell = shell();
    shell.show_closing(closing(ShutDown, &[("Writer", Asked)]));
    shell.now_ms = NO_ENTER_MS;
    assert_eq!(shell.closing_key(PasswordKey::Enter), None, "there is no first choice while it waits");
    shell.show_closing(closing(ShutDown, &[("Writer", Stays)]));
    assert_eq!(shell.closing_key(PasswordKey::Enter), None, "it asks something new");
    shell.now_ms += NO_ENTER_MS;
    assert_eq!(shell.closing_key(PasswordKey::Enter), Some(ClosingDid::Go));
    assert_eq!(shell.closing_key(PasswordKey::Escape), Some(ClosingDid::Cancel));
}

#[test]
fn the_first_key_shows_where_you_are_and_the_next_ones_go_round() {
    let mut shell = shell();
    shell.show_closing(closing(ShutDown, &[("Writer", Stays)]));
    shell.now_ms = NO_ENTER_MS;
    let mut seen = Vec::new();
    for _ in 0..4 {
        assert_eq!(shell.closing_key(PasswordKey::Next), None);
        seen.push(shell.closing.at.unwrap());
    }
    assert_eq!(seen, [ClosingDid::Go, ClosingDid::Cancel, ClosingDid::Anyway, ClosingDid::Go]);
    shell.closing_key(PasswordKey::Previous);
    assert_eq!(shell.closing_key(PasswordKey::Enter), Some(ClosingDid::Anyway));
}

#[test]
fn a_choice_that_is_made_stays_while_the_same_is_asked() {
    let mut shell = shell();
    shell.show_closing(closing(ShutDown, &[("Writer", Stays)]));
    shell.closing_key(PasswordKey::Next);
    shell.closing_key(PasswordKey::Previous);
    shell.show_closing(closing(ShutDown, &[("Writer", Frozen)]));
    assert_eq!(shell.closing.at, Some(ClosingDid::Anyway));
    shell.show_closing(closing(ShutDown, &[("Writer", Closed), ("Kitty", Asked)]));
    assert_eq!(shell.closing.at, None);
}

#[test]
fn a_list_longer_than_the_screen_says_how_many_more_there_are() {
    let mut shell = shell();
    shell.show_closing(closing(ShutDown, &(0..40).map(|i| (Box::leak(format!("App {i}").into_boxed_str()) as &str, Stays)).collect::<Vec<_>>()));
    for height in [480.0, 720.0, 1080.0] {
        let zone = [0.0, 0.0, 1280.0, height];
        let (rows, more) = shell.closing.shown_rows(zone);
        assert_eq!(rows.len() + more, 40);
        assert!(height * DOWN + HEAD + shell.closing.height(zone) <= height, "it fits on {height}");
    }
}

#[test]
fn the_marks_go_out_and_a_restart_turns_the_hands_first() {
    assert_eq!(end_look(ShutDown, 0.0), [0.0, 0.0]);
    assert_eq!(end_look(ShutDown, end_takes(ShutDown)), [1.0, 0.0]);
    assert_eq!(end_look(Restart, TURNS_MS), [0.0, std::f32::consts::TAU]);
    assert_eq!(end_look(Restart, end_takes(Restart))[0], 1.0);
    assert!(end_takes(Restart) < 1500.0 && end_takes(ShutDown) < 1000.0);
}

#[test]
fn stopped_it_leaves_nothing_behind() {
    let mut shell = shell();
    shell.show_closing(closing(ShutDown, &[("Writer", Stays)]));
    let _ = shell.tick_orb(16.0);
    shell.end_closing(false);
    let _ = shell.tick_orb(5000.0);
    assert_eq!(shell.closing.dark(), 1.0);
    shell.close_closing();
    let _ = shell.tick_orb(16.0);
    assert!(!shell.closing.out() && shell.closing.dark() == 0.0);
}
