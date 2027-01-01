use super::*;

fn checked(text: &str) -> (Apps, Option<String>) {
    let mut apps: Apps = toml::from_str(text).unwrap();
    let error = apps.check();
    (apps, error)
}

#[test]
fn untouched_spatil_asks_for_passwords_and_waits_five_seconds() {
    assert!(toml::from_str::<Passwords>("").unwrap().enabled);
    let (apps, error) = checked("");
    assert_eq!((apps.silent(), error), (Some(Duration::from_secs(5)), None));
}

#[test]
fn nought_is_never() {
    let (apps, error) = checked("silent_s = 0");
    assert_eq!((apps.silent(), error), (None, None));
}

#[test]
fn a_wait_outside_its_range_is_the_usual_one_and_says_so() {
    for bad in ["1", "61", "-5", "nan", "inf"] {
        let (apps, error) = checked(&format!("silent_s = {bad}"));
        assert_eq!(apps, Apps::default(), "{bad}");
        assert!(error.unwrap().contains("[apps] silent_s"), "{bad}");
    }
    for good in ["3", "60", "7.5"] {
        assert_eq!(checked(&format!("silent_s = {good}")).1, None, "{good}");
    }
}
