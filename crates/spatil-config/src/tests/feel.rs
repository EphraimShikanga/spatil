use super::*;

fn read(text: &str) -> (SpatilConfig, Vec<String>) {
    let mut config: SpatilConfig = toml::from_str(text).unwrap();
    let errors = check(&mut config);
    (config, errors)
}

#[test]
fn what_is_in_range_stays() {
    let (config, errors) = read("[input]\ntap_ms = 150\nhold_ms = 1000\nchoice_dim = 0\nvolume_step = 20\n[shell]\nhint_ms = 10000\nlabel_ms = 3000\ndrawer_dim = 0.9\n[animation]\ntravel_ms = 1500\ndrawer_ms = 150\n");
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!((config.input.tap_ms, config.input.hold_ms, config.input.choice_dim, config.input.volume_step), (150.0, 1000.0, 0.0, 20.0));
    assert_eq!((config.shell.hint_ms, config.shell.label_ms, config.shell.drawer_dim), (10000.0, 3000.0, 0.9));
    assert_eq!((config.animation.travel_ms, config.animation.drawer_ms), (1500.0, 150.0));
}

#[test]
fn what_is_not_is_as_usual_and_named() {
    let (config, errors) = read("[input]\ntap_ms = 5\nhold_ms = nan\nchoice_dim = 1.0\nvolume_step = 0.5\n[shell]\nhint_ms = 0\nlabel_ms = 20\ndrawer_dim = -1\n[animation]\ntravel_ms = inf\ndrawer_ms = 9000\n");
    let usual = SpatilConfig::default();
    assert_eq!(errors.len(), 9, "{errors:?}");
    assert!(errors[0].contains("tap_ms = 5") && errors[0].contains("150 to 1000") && errors[0].contains("using 400"), "{}", errors[0]);
    assert_eq!((config.input.tap_ms, config.input.hold_ms, config.input.choice_dim, config.input.volume_step), (usual.input.tap_ms, usual.input.hold_ms, usual.input.choice_dim, 5.0));
    assert_eq!((config.animation.travel_ms, config.animation.drawer_ms), (usual.animation.travel_ms, usual.animation.drawer_ms));
}

#[test]
fn picks_can_be_forgotten_at_once_and_a_line_has_a_least_width() {
    let (config, errors) = read("[search]\nremember_days = 0\n[timer]\nline_width = 1\n");
    assert_eq!((config.search.remember_days, config.timer.line_width), (0.0, 3.0));
    assert!(errors.len() == 1 && errors[0].contains("[timer] line_width = 1") && errors[0].contains("2 to 6"), "{errors:?}");
}

#[test]
fn the_usual_ones_are_in_range() {
    assert!(check(&mut SpatilConfig::default()).is_empty());
}

#[test]
fn motion_is_reduced_by_fading_trips_or_by_no_animations() {
    let reduced = |text: &str| read(text).0.reduced_motion();
    assert!(!reduced(""));
    assert!(reduced("[input]\ntravel = \"fade\"\n"));
    assert!(reduced("[animation]\nenabled = false\n"));
    assert!(!reduced("[input]\ntravel = \"a typo\"\n"), "a word it doesn't know is as usual");
}
