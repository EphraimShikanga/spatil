use super::*;

fn at(date: Date, h: i64, m: i64) -> i64 {
    ical::wall(date, h * 3600 + m * 60)
}

fn key(uid: &str) -> ItemKey {
    ItemKey { provider: ProviderId::Eds, source: "personal".into(), uid: uid.into() }
}

fn timed(title: &str, start: i64, end: i64) -> Instance {
    Instance { key: key(title), start, end, all_day: false, title: title.into(), location: None, link: None }
}

fn all_day(title: &str, date: Date, days: i64) -> Instance {
    let start = ical::wall(date, 0);
    Instance { key: key(title), start, end: start + days * DAY, all_day: true, title: title.into(), location: None, link: None }
}

fn live(instances: Vec<Instance>) -> ProviderState {
    ProviderState::Live(Items { instances, tasks: Vec::new() })
}

#[test]
fn query_windows() {
    let [grid, next] = windows((2026, 11, 27), (2026, 11));
    assert_eq!(ical::date_of(grid.0), (2026, 10, 26), "the Monday before November 1st");
    assert_eq!(ical::date_of(grid.1), (2026, 12, 8), "7 days past the month");
    assert_eq!((ical::date_of(next.0), ical::date_of(next.1)), ((2026, 11, 27), (2026, 12, 4)));
}

#[test]
fn dots_cover_every_day_touched() {
    let events = [
        all_day("Trip", (2026, 11, 28), 3),
        timed("Late", at((2026, 11, 3), 23, 0), at((2026, 11, 4), 1, 0)),
        timed("Point", at((2026, 11, 10), 9, 0), at((2026, 11, 10), 9, 0)),
        timed("To midnight", at((2026, 11, 12), 22, 0), at((2026, 11, 13), 0, 0)),
    ];
    let mut days: Vec<Date> = event_days(&events).into_iter().collect();
    days.sort();
    assert_eq!(days, vec![(2026, 11, 3), (2026, 11, 4), (2026, 11, 10), (2026, 11, 12), (2026, 11, 28), (2026, 11, 29), (2026, 11, 30)]);
}

#[test]
fn upcoming_matches_the_design() {
    let mut review = timed("Design review", at((2026, 11, 27), 15, 0), at((2026, 11, 27), 15, 45));
    review.link = Some("https://meet.google.com/abc-defg-hij".into());
    let events = [
        timed("Breakfast", at((2026, 11, 27), 8, 0), at((2026, 11, 27), 9, 0)),
        all_day("Spatil 0.3 release", (2026, 11, 28), 1),
        timed("Gym", at((2026, 11, 27), 18, 30), at((2026, 11, 27), 19, 0)),
        review,
        timed("Dentist", at((2026, 11, 30), 10, 0), at((2026, 11, 30), 11, 0)),
    ];
    let list = upcoming(&events, at((2026, 11, 27), 14, 32));
    assert_eq!(list.len(), 3);
    assert_eq!(
        list[0],
        Upcoming {
            key: key("Design review"),
            date: (2026, 11, 27),
            start: "15:00".into(),
            end: Some("15:45".into()),
            day_label: None,
            title: "Design review".into(),
            detail: Some("In 28 min · video call".into()),
            join: true,
            link: Some("https://meet.google.com/abc-defg-hij".into()),
        }
    );
    assert_eq!((list[1].title.as_str(), list[1].start.as_str(), list[1].end.as_deref(), list[1].detail.as_deref()), ("Gym", "18:30", Some("19:00"), None));
    assert_eq!((list[2].title.as_str(), list[2].day_label.as_deref(), list[2].date), ("Spatil 0.3 release", Some("Sat"), (2026, 11, 28)));
    assert!(!list[2].join);
}

#[test]
fn upcoming_ordering_and_limits() {
    let events = [
        all_day("Holiday", (2026, 11, 27), 1),
        timed("Ongoing", at((2026, 11, 27), 14, 0), at((2026, 11, 27), 15, 0)),
        timed("Far", at((2026, 12, 4), 9, 0), at((2026, 12, 4), 10, 0)),
        timed("Past", at((2026, 11, 27), 9, 0), at((2026, 11, 27), 10, 0)),
    ];
    let now = at((2026, 11, 27), 14, 32);
    let list = upcoming(&events, now);
    let titles: Vec<&str> = list.iter().map(|u| u.title.as_str()).collect();
    assert_eq!(titles, vec!["Ongoing", "Holiday"], "a week out is past the list; finished events drop");
    assert_eq!(list[0].detail.as_deref(), Some("Now"));
    assert_eq!((list[1].day_label.as_deref(), list[1].start.as_str()), (Some("All day"), ""));
    assert!(upcoming(&[], now).is_empty(), "the empty state");
}

#[test]
fn first_row_details() {
    let now = at((2026, 11, 27), 9, 0);
    let mut ev = timed("Planning", at((2026, 11, 27), 11, 5), at((2026, 11, 27), 12, 0));
    ev.location = Some("Room 4".into());
    assert_eq!(upcoming(std::slice::from_ref(&ev), now)[0].detail.as_deref(), Some("In 2 h 05 min · Room 4"));
    ev.start = at((2026, 11, 27), 12, 0);
    assert_eq!(upcoming(std::slice::from_ref(&ev), now)[0].detail.as_deref(), Some("In 3 h · Room 4"));
    ev.start = at((2026, 11, 27), 9, 0) + 30;
    assert_eq!(upcoming(std::slice::from_ref(&ev), now)[0].detail.as_deref(), Some("In 1 min · Room 4"));
    let mut tomorrow = timed("", at((2026, 11, 28), 9, 0), at((2026, 11, 28), 10, 0));
    tomorrow.location = Some("Café".into());
    let row = &upcoming(std::slice::from_ref(&tomorrow), now)[0];
    assert_eq!((row.title.as_str(), row.day_label.as_deref(), row.detail.as_deref()), ("Untitled event", Some("Sat"), Some("Café")));
}

#[test]
fn aggregate_is_absent_only_when_every_provider_is() {
    let mut cals = Calendars::new(&[ProviderId::Eds]);
    assert!(!cals.is_absent() && !cals.is_live(), "pending until the first report");
    cals.apply(ProviderUpdate { provider: ProviderId::Eds, state: ProviderState::Absent });
    assert!(cals.is_absent());
    assert!(Calendars::new(&[]).is_absent(), "no providers at all");
    let gym = timed("Gym", at((2026, 11, 27), 18, 30), at((2026, 11, 27), 19, 0));
    cals.apply(ProviderUpdate { provider: ProviderId::Eds, state: live(vec![gym]) });
    assert!(cals.is_live() && !cals.is_absent());
    assert!(cals.has_events_on((2026, 11, 27)));
    assert_eq!(cals.upcoming(at((2026, 11, 27), 9, 0)).len(), 1);
    cals.apply(ProviderUpdate { provider: ProviderId::Eds, state: live(Vec::new()) });
    assert!(!cals.has_events_on((2026, 11, 27)), "a new report replaces the provider's items");
}

#[test]
fn merge_sorts_and_drops_duplicate_uids() {
    let a = timed("B", at((2026, 11, 27), 10, 0), at((2026, 11, 27), 11, 0));
    let mut twin = a.clone();
    twin.key.source = "work".into();
    let b = timed("A", at((2026, 11, 27), 9, 0), at((2026, 11, 27), 9, 30));
    let mut task = Task { key: key("t1"), title: "Pay rent".into(), due: Some(at((2026, 11, 30), 0, 0)), due_all_day: true, done: false };
    let done = Task { done: true, ..task.clone() };
    task.key.uid = "t2".into();
    let state = ProviderState::Live(Items { instances: vec![a, twin, b], tasks: vec![done, task] });
    let items = merge([&state, &ProviderState::Absent]);
    let titles: Vec<&str> = items.instances.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(titles, vec!["A", "B"]);
    assert_eq!(items.instances[1].key.source, "personal");
    assert_eq!((items.tasks[0].done, items.tasks[1].done), (false, true), "open tasks first");
}

#[test]
fn meeting_links() {
    let meet = "https://meet.google.com/abc-defg-hij";
    assert_eq!(meeting_link(None, None, Some(&format!("Join: {meet}\nOr dial in"))).as_deref(), Some(meet));
    assert_eq!(
        meeting_link(None, Some("https://us02web.zoom.us/j/123?pwd=x."), None).as_deref(),
        Some("https://us02web.zoom.us/j/123?pwd=x")
    );
    assert!(meeting_link(None, None, Some("<a href=\"https://teams.microsoft.com/l/meetup-join/1\">Join</a>")).is_some());
    assert_eq!(meeting_link(None, Some("meet.google.com/abc-defg-hij"), None).as_deref(), Some(meet));
    assert_eq!(meeting_link(Some("https://example.org/event"), None, None).as_deref(), Some("https://example.org/event"));
    assert_eq!(meeting_link(Some("http://example.org/event"), None, None), None, "a plain http URL is not a call");
    assert_eq!(meeting_link(None, Some("https://example.org/room"), Some("Bring snacks")), None);
    assert_eq!(meeting_link(None, None, Some("https://notzoom.us/j/1 and https://zoom.us.evil.com/j")), None);
    assert_eq!(meeting_link(None, Some("Room 4"), None), None);
    assert!(is_meeting("HTTPS://Meet.Google.com/x"));
}

#[test]
fn a_picked_day_lists_all_of_it() {
    let day = (2026, 11, 27);
    let mut late = timed("Late", at((2026, 11, 26), 23, 0), at(day, 1, 30));
    late.location = Some("Home".into());
    let events = [
        timed("Lunch", at(day, 12, 0), at(day, 13, 0)),
        late,
        all_day("Trip", (2026, 11, 26), 3),
        timed("Tomorrow", at((2026, 11, 28), 9, 0), at((2026, 11, 28), 10, 0)),
        timed("Ended", at((2026, 11, 26), 20, 0), at(day, 0, 0)),
    ];
    let now = at((2026, 11, 20), 9, 0);
    let list = on_day(&events, day, now);
    let rows: Vec<(&str, &str, Option<&str>, Option<&str>)> =
        list.iter().map(|u| (u.title.as_str(), u.start.as_str(), u.end.as_deref(), u.day_label.as_deref())).collect();
    assert_eq!(rows, [("Trip", "", None, Some("All day")), ("Late", "00:00", Some("01:30"), None), ("Lunch", "12:00", Some("13:00"), None)]);
    assert!(list.iter().all(|u| u.date == day));
    assert!(on_day(&events, (2026, 12, 9), now).is_empty());
}
