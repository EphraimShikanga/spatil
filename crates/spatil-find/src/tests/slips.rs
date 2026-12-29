use super::*;

fn near(typed: &str, word: &str) -> bool {
    Typo::new(typed).near(word)
}

#[test]
fn one_slip_in_a_short_word_and_two_in_a_long_one() {
    for typed in ["fierfox", "firefx", "firrefox", "firefix", "irefox", "firef"] {
        assert!(near(typed, "firefox"), "{typed}");
    }
    assert!(!near("firfx", "firefox"), "two slips in five letters");
    assert!(near("thunbderbrd", "thunderbird"));
    assert!(!near("thubdrbrd", "thunderbird"), "three");
}

#[test]
fn a_short_word_has_to_be_right() {
    assert!(near("zen", "zenith") && !near("zne", "zen"));
    assert!(!Typo::new("zen").may_be() && Typo::new("brow").may_be());
}

#[test]
fn a_very_long_word_has_to_be_right() {
    let long = "a".repeat(MOST + 5);
    assert!(near(&long, &long) && near(&long[..MOST], &long));
    assert!(!near(&format!("b{long}"), &long));
}
