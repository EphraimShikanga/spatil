use super::*;

#[test]
fn picks_the_newest_service_version() {
    let names: Vec<String> = [
        "org.gnome.evolution.dataserver.Sources4",
        "org.gnome.evolution.dataserver.Sources5",
        "org.gnome.evolution.dataserver.Calendar8",
        "org.gnome.evolution.dataserver.Calendar8.Subprocess.Backend",
        "org.gnome.evolution.dataserver.CalendarX",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(pick_service(&names, SOURCES_PREFIX).as_deref(), Some("org.gnome.evolution.dataserver.Sources5"));
    assert_eq!(pick_service(&names, CALENDAR_PREFIX).as_deref(), Some("org.gnome.evolution.dataserver.Calendar8"));
    assert_eq!(pick_service(&names[..1], CALENDAR_PREFIX), None);
}

#[test]
fn enabled_calendar_sources() {
    let s = |uid: &str, data: &str| (uid.to_string(), data.to_string());
    let sources = [
        s("personal", "[Data Source]\nDisplayName=Personal\nEnabled=true\nParent=local-stub\n\n[Calendar]\nBackendName=local\nSelected=true\n"),
        s("local-stub", "[Data Source]\nDisplayName=On This Computer\nEnabled=true\n"),
        s("hidden", "[Data Source]\nEnabled=true\n[Calendar]\nSelected=false\n"),
        s("off", "[Data Source]\nEnabled=false\n[Calendar]\nBackendName=caldav\n"),
        s("google", "[Data Source]\nEnabled=true\n[Collection]\nCalendarEnabled=false\n"),
        s("google-cal", "[Data Source]\nEnabled=true\nParent=google\n[Calendar]\nBackendName=caldav\n"),
        s("work", "[Data Source]\nEnabled=true\n[Collection]\nCalendarEnabled=true\n"),
        s("work-cal", "[Data Source]\nEnabled=true\nParent=work\n[Calendar]\n"),
        s("orphan", "[Data Source]\nEnabled=true\nParent=gone\n[Calendar]\n"),
        s("contacts", "[Data Source]\nEnabled=true\n[Address Book]\nBackendName=local\n"),
    ];
    assert_eq!(calendar_sources(&sources), vec!["orphan", "personal", "work-cal"]);
}

#[test]
fn removed_ids() {
    assert_eq!(removed_id("abc"), ("abc".into(), String::new()));
    assert_eq!(removed_id("abc\n20261127T150000Z"), ("abc".into(), "20261127T150000Z".into()));
}

#[test]
fn range_sexps() {
    let at = |d: Date, h: i64, m: i64| ical::wall(d, h * 3600 + m * 60);
    let one = range_sexp(&[(at((2026, 11, 1), 0, 0), at((2026, 12, 8), 12, 30))]);
    assert_eq!(one, r#"(occur-in-time-range? (make-time "20261101T000000Z") (make-time "20261208T123000Z"))"#);
    assert!(range_sexp(&[(0, DAY), (DAY, 2 * DAY)]).starts_with("(or (occur-in-time-range? "));
}

#[test]
fn ical_text_to_instances() {
    let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:r\r\nDTSTART;TZID=Europe/Berlin:20261127T130000\r\n\
        DTEND;TZID=Europe/Berlin:20261127T134500\r\nSUMMARY:Design\r\n  review\r\nLOCATION:https://us02web.zoom.us/j/1\r\n\
        END:VEVENT\r\nEND:VCALENDAR\r\n";
    let (events, _) = ical::parse_calendar(text);
    let zones: HashMap<String, Zone> =
        [("Europe/Berlin".to_string(), Zone::from_posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap())].into_iter().collect();
    let local = Zone::fixed(3 * 3600);
    let got = instances("personal", &events, &zones, &local, &super::super::windows((2026, 11, 27), (2026, 11)));
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].key, ItemKey { provider: ProviderId::Eds, source: "personal".into(), uid: "r".into() });
    assert_eq!((ical::hm(got[0].start), ical::hm(got[0].end)), ("15:00".into(), "15:45".into()));
    assert_eq!(got[0].title, "Design review");
    assert_eq!(got[0].link.as_deref(), Some("https://us02web.zoom.us/j/1"));
    assert!(instances("personal", &events, &zones, &local, &super::super::windows((2027, 1, 10), (2027, 1))).is_empty());
}

#[test]
fn view_changes_update_the_store() {
    let mut cal = Cal {
        uid: "c".into(),
        bus: "b".into(),
        path: OwnedObjectPath::try_from("/x").unwrap(),
        view: None,
        objects: HashMap::new(),
        vtimezones: HashMap::new(),
        zones: HashMap::new(),
        missing: HashSet::new(),
    };
    cal.add("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20261127T150000Z\r\nSUMMARY:One\r\nEND:VEVENT\r\n");
    cal.add("BEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:20261128T150000Z\r\nDTSTART:20261128T160000Z\r\nEND:VEVENT\r\n");
    cal.add("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20261127T150000Z\r\nSUMMARY:Renamed\r\nEND:VEVENT\r\n");
    assert_eq!(cal.objects.len(), 2);
    assert_eq!(cal.objects[&("a".into(), String::new())].summary, "Renamed");
    cal.remove("a\n20261128T150000Z");
    assert_eq!(cal.objects.len(), 1);
    cal.remove("a");
    assert!(cal.objects.is_empty());
}
