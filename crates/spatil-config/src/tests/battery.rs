use super::*;

fn checked(text: &str) -> ([f32; 2], Vec<String>) {
    let mut battery: BatteryWarnings = toml::from_str(text).unwrap();
    let wrong = battery.check();
    ([battery.warn_at, battery.last_warn_at], wrong)
}

#[test]
fn untouched_it_warns_at_fifteen_and_at_five() {
    assert_eq!(checked(""), ([15.0, 5.0], vec![]));
    assert_eq!(checked("warn_at = 50\nlast_warn_at = 20"), ([50.0, 20.0], vec![]));
}

#[test]
fn out_of_its_range_is_the_usual_one_and_says_so() {
    for (text, name) in [("warn_at = 4", "warn_at"), ("warn_at = 51", "warn_at"), ("last_warn_at = 1", "last_warn_at"), ("last_warn_at = nan", "last_warn_at")] {
        let (at, wrong) = checked(text);
        assert_eq!(at, [15.0, 5.0], "{text}");
        assert!(wrong.len() == 1 && wrong[0].contains(&format!("[battery] {name}")), "{wrong:?}");
    }
}

#[test]
fn the_last_one_is_always_below_the_first() {
    assert_eq!(checked("last_warn_at = 15").0, [15.0, 5.0]);
    let (at, wrong) = checked("warn_at = 5");
    assert_eq!(at, [5.0, 4.0]);
    assert!(wrong[0].contains("less than warn_at"));
}
