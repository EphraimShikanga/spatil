use super::*;

const DAYS: f32 = 90.0;

fn worth(habits: &Habits, app: &str, today: u32) -> f32 {
    habits.weights(today, DAYS).into_iter().find(|(id, _)| id == app).map_or(0.0, |(_, weight)| weight)
}

#[test]
fn a_pick_is_worth_half_after_a_third_of_the_days() {
    let mut habits = Habits::default();
    habits.pick("zed", 100, DAYS);
    habits.pick("zed", 100, DAYS);
    assert_eq!(worth(&habits, "zed", 100), 2.0);
    assert!((worth(&habits, "zed", 130) - 1.0).abs() < 1e-4);
    habits.pick("zed", 130, DAYS);
    assert!((worth(&habits, "zed", 130) - 2.0).abs() < 1e-2);
}

#[test]
fn what_you_use_now_passes_what_you_used_to() {
    let mut habits = Habits::default();
    (0..10).for_each(|_| habits.pick("old", 0, DAYS));
    (0..5).for_each(|_| habits.pick("new", 60, DAYS));
    assert!(worth(&habits, "new", 60) > worth(&habits, "old", 60));
}

#[test]
fn it_is_gone_after_the_days_and_with_none_nothing_is_kept() {
    let mut habits = Habits::default();
    habits.pick("zed", 100, DAYS);
    assert!(!habits.forget(189, DAYS) && habits.forget(190, DAYS) && habits.is_empty());
    habits.pick("zed", 100, DAYS);
    habits.pick("kitty", 100, 0.0);
    assert!(habits.is_empty());
}

#[test]
fn a_clock_set_back_loses_nothing() {
    let mut habits = Habits::default();
    habits.pick("zed", 100, DAYS);
    assert_eq!(worth(&habits, "zed", 50), 1.0);
}

#[test]
fn it_is_written_with_the_rest_and_read_again() {
    let mut state = crate::SessionState::default();
    state.shell.pinned_apps = vec!["zen".into()];
    state.shell.picked_apps.pick("org.kde.dolphin", 20000, DAYS);
    let text = toml::to_string(&state).unwrap();
    let again: crate::SessionState = toml::from_str(&text).unwrap();
    assert_eq!(again.shell.picked_apps, state.shell.picked_apps, "{text}");
    assert!(!toml::to_string(&crate::SessionState::default()).unwrap().contains("picked"));
}
