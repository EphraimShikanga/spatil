use super::*;

fn entry(kind: Kind, names: &[&str], words: &[&str]) -> Entry {
    let own = |list: &[&str]| list.iter().map(|text| text.to_string()).collect();
    Entry { kind, names: own(names), words: own(words), app: None, at: None, weight: 0.0 }
}

fn app(name: &str, words: &[&str]) -> Entry {
    entry(Kind::App, &[name], words)
}

/// Every entry's key is its first name.
fn shelf(entries: &[Entry]) -> Shelf<String> {
    let mut shelf = Shelf::default();
    entries.iter().for_each(|entry| shelf.put(entry.names[0].clone(), entry));
    shelf
}

fn found(typed: &str, entries: &[Entry]) -> Vec<String> {
    keys(ask(&[&shelf(entries)], &Question { text: typed, ..Default::default() }))
}

fn keys(hits: Vec<Hit<String>>) -> Vec<String> {
    hits.into_iter().map(|hit| hit.key).collect()
}

#[test]
fn what_fits_best_comes_first() {
    let apps = [
        app("Boxes", &["Virtual Machines", "zebra"]),
        app("Citizen", &[]),
        app("My Zed", &[]),
        app("Other", &["prize"]),
        app("Zed", &["Text Editor"]),
        app("Zen Browser", &["web"]),
    ];
    assert_eq!(found("ze", &apps), ["Zed", "Zen Browser", "My Zed", "Citizen", "Boxes"]);
    assert_eq!(found("web", &apps), ["Zen Browser"]);
    assert_eq!(found("machines", &apps), ["Boxes"]);
    assert_eq!(found("rize", &apps), Vec::<String>::new(), "a keyword only counts from its start");
    assert_eq!(found("zen br", &apps), ["Zen Browser"]);
    assert_eq!(found("  ZED  ", &apps), ["Zed", "My Zed"]);
}

#[test]
fn words_can_come_in_any_order() {
    let apps = [app("Mail for Zen", &[]), app("Zen Mail", &["post"]), app("Zen Browser", &["mail"])];
    assert_eq!(found("mail zen", &apps), ["Mail for Zen", "Zen Mail", "Zen Browser"]);
    assert_eq!(found("zen post", &apps), ["Zen Mail"]);
    assert_eq!(found("zen nothing", &apps), Vec::<String>::new());
    let hits = ask(&[&shelf(&apps)], &Question { text: "mail zen", ..Default::default() });
    assert_eq!(hits.iter().map(|hit| hit.fit).collect::<Vec<_>>(), [Fit::Apart, Fit::Apart, Fit::About]);
}

#[test]
fn nothing_typed_finds_nothing() {
    let apps = [app("Zed", &[])];
    for typed in ["", "   ", "\u{1}", "\u{3}\u{2}"] {
        assert!(found(typed, &apps).is_empty());
    }
}

#[test]
fn capitals_and_accents_dont_matter() {
    assert_eq!(fold("  ÉCRAN \t Größe\u{a0}Łódź "), "ecran grosse lodz");
    assert_eq!(fold("e\u{301}te\u{301}"), "ete");
    assert_eq!(found("ecr", &[app("Écran", &[])]), ["Écran"]);
    assert_eq!(found("ÉCR", &[app("Ecran", &[])]), ["Ecran"]);
    assert_eq!(found("файл", &[app("Файлы", &[])]), ["Файлы"]);
    assert_eq!(found("c++", &[app("Dev-C++", &[])]), ["Dev-C++"]);
}

#[test]
fn a_better_fit_comes_before_what_you_use_most() {
    let used = |name: &str, weight: f32| Entry { weight, ..app(name, &[]) };
    let apps = [used("Firefox", 1.0), used("Files", 9.0), used("Wi-Fi", 50.0), used("Fish", 0.0)];
    assert_eq!(found("fi", &apps), ["Files", "Firefox", "Fish", "Wi-Fi"]);
}

#[test]
fn of_two_that_fit_alike_the_first_added_stays_first() {
    let mut shelf = shelf(&[app("Zed", &[]), app("Zebra", &[])]);
    shelf.put("Zed".into(), &app("Zed", &["editor"]));
    assert_eq!(keys(ask(&[&shelf], &Question { text: "ze", ..Default::default() })), ["Zed", "Zebra"]);
}

#[test]
fn a_window_comes_before_its_app_and_the_last_used_first() {
    let window = |title: &str, at| Entry { at: Some(at), weight: 4.0, ..entry(Kind::Window, &[title, "Zen Browser"], &[]) };
    let windows = shelf(&[window("Old page", 10), window("New page", 20)]);
    let others = shelf(&[Entry { weight: 4.0, ..app("Zen Browser", &[]) }, entry(Kind::Workspace, &["Zen garden"], &[])]);
    let ask = |shelves: &[&Shelf<String>], most| keys(ask(shelves, &Question { text: "zen", most, ..Default::default() }));
    assert_eq!(ask(&[&windows, &others], 0), ["New page", "Old page", "Zen Browser", "Zen garden"]);
    assert_eq!(ask(&[&others, &windows], 0), ask(&[&windows, &others], 0), "whichever shelf is asked first");
    assert_eq!(ask(&[&others, &windows], 2), ["New page", "Old page"]);
}

#[test]
fn mistakes_are_forgiven_when_little_else_fits() {
    let apps = [app("Firefox", &[]), app("Files", &[]), app("Fire Fighter", &[])];
    let ask = |text, forgiving| keys(ask(&[&shelf(&apps)], &Question { text, forgiving, ..Default::default() }));
    assert_eq!(ask("fierfox", true), ["Firefox"]);
    assert!(ask("fierfox", false).is_empty());
    assert_eq!(ask("fire", true), ["Firefox", "Fire Fighter", "Files"], "a slip comes last");
    let many: Vec<Entry> = ["Fire a", "Fire b", "Fire c", "Files"].iter().map(|name| app(name, &[])).collect();
    let hits = super::ask(&[&shelf(&many)], &Question { text: "fire", forgiving: true, ..Default::default() });
    assert_eq!(hits.len(), 3, "enough fits");
}

#[test]
fn kind_app_and_time_can_be_asked_for() {
    let window = |title: &str, app: &str, at| Entry { app: Some(app.into()), at: Some(at), ..entry(Kind::Window, &[title], &[]) };
    let shelf = shelf(&[window("Page one", "zen", 10), window("Page two", "zen", 20), window("Page three", "ark", 30), app("Pages", &[])]);
    let ask = |question: Question| keys(ask(&[&shelf], &Question { text: "page", ..question }));
    assert_eq!(ask(Question { kinds: &[Kind::App], ..Default::default() }), ["Pages"]);
    assert_eq!(ask(Question { app: Some("zen"), ..Default::default() }), ["Page two", "Page one"]);
    assert_eq!(ask(Question { since: Some(20), ..Default::default() }), ["Page three", "Page two"]);
    assert_eq!(ask(Question { since: Some(15), until: Some(25), ..Default::default() }), ["Page two"]);
}

#[test]
fn an_entry_that_changes_or_goes_leaves_nothing_behind() {
    let mut shelf = shelf(&[app("One", &["first"]), app("Two", &[]), app("Three", &["last"])]);
    shelf.put("Two".into(), &app("Another", &["middle"]));
    let ask = |shelf: &Shelf<String>, text| keys(ask(&[shelf], &Question { text, ..Default::default() }));
    assert!(ask(&shelf, "two").is_empty());
    assert_eq!((ask(&shelf, "anoth"), ask(&shelf, "middle")), (vec!["Two".to_string()], vec!["Two".to_string()]));
    assert_eq!((ask(&shelf, "first"), ask(&shelf, "last")), (vec!["One".to_string()], vec!["Three".to_string()]));
    shelf.remove(&"One".into());
    shelf.remove(&"never there".into());
    assert_eq!((shelf.len(), ask(&shelf, "last")), (2, vec!["Three".to_string()]));
    assert!(ask(&shelf, "first").is_empty());
    shelf.remove(&"Three".into());
    shelf.remove(&"Two".into());
    assert!(shelf.is_empty() && shelf.text.is_empty());
}

#[test]
fn control_characters_in_a_title_break_nothing() {
    let shelf = shelf(&[app("A\u{2}b\u{1}c\u{3}d", &["e\u{3}f"]), app("Next", &[])]);
    let ask = |text| keys(ask(&[&shelf], &Question { text, ..Default::default() }));
    assert_eq!(ask("abcd").len(), 1);
    assert_eq!(ask("ef").len(), 1);
    assert_eq!(ask("next"), ["Next"]);
    assert_eq!(ask("d n"), Vec::<String>::new(), "nothing runs from one entry into the next");
}
