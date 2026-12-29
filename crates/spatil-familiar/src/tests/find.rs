use super::*;

fn found(typed: &str, apps: &[(&str, &[&str])]) -> Vec<String> {
    let words: Vec<Words> = apps.iter().map(|(name, others)| Words::new(name, others.iter().copied())).collect();
    find(typed, &words).into_iter().map(|i| apps[i].0.to_string()).collect()
}

#[test]
fn what_fits_best_comes_first() {
    let apps: &[(&str, &[&str])] = &[
        ("Boxes", &["Virtual Machines", "zebra"]),
        ("Citizen", &[]),
        ("My Zed", &[]),
        ("Other", &["prize"]),
        ("Zed", &["Text Editor"]),
        ("Zen Browser", &["web"]),
    ];
    assert_eq!(found("ze", apps), ["Zed", "Zen Browser", "My Zed", "Citizen", "Boxes"]);
    assert_eq!(found("web", apps), ["Zen Browser"]);
    assert_eq!(found("machines", apps), ["Boxes"]);
    assert_eq!(found("rize", apps), Vec::<String>::new(), "a keyword only counts from its start");
    assert_eq!(found("zen br", apps), ["Zen Browser"]);
    assert_eq!(found("  ZED  ", apps), ["Zed", "My Zed"]);
}

#[test]
fn nothing_typed_finds_nothing() {
    assert!(found("", &[("Zed", &[])]).is_empty());
    assert!(found("   ", &[("Zed", &[])]).is_empty());
}

#[test]
fn capitals_and_accents_dont_matter() {
    assert_eq!(fold("  ÉCRAN \t Größe\u{a0}Łódź "), "ecran grosse lodz");
    assert_eq!(fold("e\u{301}te\u{301}"), "ete");
    assert_eq!(found("ecr", &[("Écran", &[])]), ["Écran"]);
    assert_eq!(found("ÉCR", &[("Ecran", &[])]), ["Ecran"]);
    assert_eq!(found("файл", &[("Файлы", &[])]), ["Файлы"]);
    assert_eq!(found("c++", &[("Dev-C++", &[])]), ["Dev-C++"]);
}
