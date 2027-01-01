use super::*;

fn checked(text: &str) -> (Seeing, Vec<String>) {
    let mut seeing: Seeing = toml::from_str(text).unwrap();
    let wrong = seeing.check();
    (seeing, wrong)
}

#[test]
fn what_is_in_range_stays() {
    let (seeing, wrong) = checked("size = 1.5\ncontrast = \"More\"\nmagnifier_step = 2\nmagnifier_follows = \"edge\"\nmagnifier_typing = false");
    assert!(wrong.is_empty());
    assert!(seeing.size == 1.5 && seeing.more_contrast() && seeing.follows_at_the_edge() && !seeing.magnifier_typing);
    assert_eq!(checked("").0, Seeing::default());
}

#[test]
fn what_is_not_goes_back_and_says_so() {
    for (text, name) in [
        ("size = 0.9", "size"),
        ("size = 2.5", "size"),
        ("size = nan", "size"),
        ("magnifier_step = 1", "magnifier_step"),
        ("contrast = \"high\"", "contrast"),
        ("magnifier_follows = \"never\"", "magnifier_follows"),
    ] {
        let (seeing, wrong) = checked(text);
        assert_eq!(seeing, Seeing::default(), "{text}");
        assert!(wrong.len() == 1 && wrong[0].contains(name), "{text}: {wrong:?}");
    }
}
