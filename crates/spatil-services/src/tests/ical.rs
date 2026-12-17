use super::*;

const NY_POSIX: &str = "EST5EDT,M3.2.0,M11.1.0";

fn event(text: &str) -> Event {
    parse_calendar(text).0.into_iter().next().expect("one VEVENT")
}

fn zones(pairs: &[(&str, Zone)]) -> HashMap<String, Zone> {
    pairs.iter().map(|(k, z)| (k.to_string(), z.clone())).collect()
}

fn at(date: Date, h: i64, m: i64) -> i64 {
    wall(date, h * 3600 + m * 60)
}

#[test]
fn civil_round_trip_and_weekday() {
    for z in [-800_000, -1, 0, 1, 20_000, 20_784, 2_000_000] {
        assert_eq!(days_from_civil(civil_from_days(z)), z);
    }
    assert_eq!(days_from_civil((1970, 1, 1)), 0);
    assert_eq!(weekday(days_from_civil((2026, 11, 27))), 4, "a Friday");
    assert_eq!(weekday(days_from_civil((2000, 1, 1))), 5, "a Saturday");
    assert_eq!(hm(at((2026, 11, 27), 9, 5)), "09:05");
}

#[test]
fn unfolds_crlf_and_lf_continuations() {
    let lines = unfold("BEGIN:VEVENT\r\nSUMMARY:Design re\r\n view of\r\n\t the orb\r\nEND:VEVENT\n");
    assert_eq!(lines, vec!["BEGIN:VEVENT", "SUMMARY:Design review of the orb", "END:VEVENT"]);
    assert_eq!(unfold("DESCRIPTION:caf\n é"), vec!["DESCRIPTION:café"]);
}

#[test]
fn content_lines_with_quoted_params() {
    let p = parse_line(r#"DTSTART;TZID="America/New_York":20261127T090000"#).unwrap();
    assert_eq!((p.name.as_str(), p.param("TZID"), p.value.as_str()), ("DTSTART", Some("America/New_York"), "20261127T090000"));
    let p = parse_line(r#"attendee;CN="Doe, Jane: PM";ROLE=REQ-PARTICIPANT:mailto:j@x.org"#).unwrap();
    assert_eq!(p.name, "ATTENDEE");
    assert_eq!(p.param("CN"), Some("Doe, Jane: PM"));
    assert_eq!(p.value, "mailto:j@x.org");
    assert_eq!(parse_line("no colon here"), None);
}

#[test]
fn parses_events_without_alarm_bleed() {
    let ev = event(
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:abc\r\nDTSTART:20261127T150000Z\r\nDTEND:20261127T154500Z\r\n\
         SUMMARY:Design\\, review\r\nLOCATION:Room 4\\; east\r\nDESCRIPTION:Line one\\nLine two\r\n\
         BEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:Reminder\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    );
    assert_eq!(ev.uid, "abc");
    assert_eq!(ev.summary, "Design, review");
    assert_eq!(ev.location.as_deref(), Some("Room 4; east"));
    assert_eq!(ev.description.as_deref(), Some("Line one\nLine two"));
    assert_eq!(ev.start, Time::Utc(at((2026, 11, 27), 15, 0)));
    assert_eq!(ev.end, Some(Time::Utc(at((2026, 11, 27), 15, 45))));
}

#[test]
fn times_all_day_utc_floating_and_zoned() {
    let p = |l: &str| Time::of(&parse_line(l).unwrap());
    assert_eq!(p("DTSTART;VALUE=DATE:20261128"), vec![Time::Date((2026, 11, 28))]);
    assert_eq!(p("DTSTART:20261128"), vec![Time::Date((2026, 11, 28))]);
    assert_eq!(p("DTSTART:20261128T183000Z"), vec![Time::Utc(at((2026, 11, 28), 18, 30))]);
    assert_eq!(p("DTSTART:20261128T183000"), vec![Time::Floating(at((2026, 11, 28), 18, 30))]);
    assert_eq!(p("DTSTART;TZID=Europe/Berlin:20261128T183000"), vec![Time::Zoned(at((2026, 11, 28), 18, 30), "Europe/Berlin".into())]);
    assert_eq!(p("EXDATE:20261201T090000Z,20261208T090000Z").len(), 2);
    assert_eq!(p("RDATE;VALUE=PERIOD:20261201T090000Z/PT1H"), vec![Time::Utc(at((2026, 12, 1), 9, 0))]);
    assert!(p("DTSTART:20261131T090000").is_empty(), "no November 31");
}

#[test]
fn durations() {
    let d = |days, secs| Some(Duration { days, secs });
    assert_eq!(parse_duration("PT1H30M"), d(0, 5400));
    assert_eq!(parse_duration("P1D"), d(1, 0));
    assert_eq!(parse_duration("P2W"), d(14, 0));
    assert_eq!(parse_duration("-PT15M"), d(0, -900));
    assert_eq!(parse_duration("P1DT2H"), d(1, 7200));
    assert_eq!(parse_duration("PT"), None);
    assert_eq!(parse_duration("P1H"), None);
}

#[test]
fn nominal_days_span_dst_in_wall_time() {
    let (events, _) = parse_calendar(
        "BEGIN:VEVENT\r\nUID:d\r\nDTSTART;TZID=America/New_York:20260307T120000\r\nDURATION:P1D\r\nEND:VEVENT\r\n\
         BEGIN:VEVENT\r\nUID:h\r\nDTSTART;TZID=America/New_York:20260307T120000\r\nDURATION:PT24H\r\nEND:VEVENT\r\n\
         BEGIN:VEVENT\r\nUID:e\r\nDTSTART;TZID=America/New_York:20260307T120000\r\nDTEND;TZID=America/New_York:20260308T120000\r\nEND:VEVENT\r\n",
    );
    let z = zones(&[("America/New_York", Zone::from_posix(NY_POSIX).unwrap())]);
    let occ = expand(&events, &z, &Zone::utc(), at((2026, 3, 1), 0, 0), at((2026, 3, 31), 0, 0));
    let span = |uid: &str| occ.iter().find(|o| events[o.index].uid == uid).map(|o| (o.start, o.end)).unwrap();
    assert_eq!(span("d"), (at((2026, 3, 7), 17, 0), at((2026, 3, 8), 16, 0)), "P1D ends at 12:00 EDT, 23 h later");
    assert_eq!(span("h"), (at((2026, 3, 7), 17, 0), at((2026, 3, 8), 17, 0)), "PT24H is exact");
    assert_eq!(span("e"), (at((2026, 3, 7), 17, 0), at((2026, 3, 8), 16, 0)));
}

#[test]
fn posix_rules_northern_and_southern() {
    let ny = Zone::from_posix(NY_POSIX).unwrap();
    let utc = |d: Date, h: i64| wall(d, h * 3600);
    assert_eq!(ny.offset_at(utc((2026, 1, 15), 12)), -5 * 3600);
    assert_eq!(ny.offset_at(utc((2026, 7, 15), 12)), -4 * 3600);
    // 2026-03-08 02:00 EST = 07:00 UTC.
    assert_eq!(ny.offset_at(utc((2026, 3, 8), 7) - 1), -5 * 3600);
    assert_eq!(ny.offset_at(utc((2026, 3, 8), 7)), -4 * 3600);
    let syd = Zone::from_posix("AEST-10AEDT,M10.1.0,M4.1.0/3").unwrap();
    assert_eq!(syd.offset_at(utc((2026, 1, 15), 0)), 11 * 3600);
    assert_eq!(syd.offset_at(utc((2026, 7, 15), 0)), 10 * 3600);
    let fixed = Zone::from_posix("EAT-3").unwrap();
    assert_eq!(fixed.offset_at(0), 3 * 3600);
    assert_eq!(Zone::from_posix("<+0530>-5:30").unwrap().offset_at(0), 5 * 3600 + 1800);
    assert!(Zone::from_posix("garbage,,").is_none());
}

#[test]
fn local_to_utc_in_gaps_and_overlaps() {
    let ny = Zone::from_posix(NY_POSIX).unwrap();
    // Spring forward: 02:30 does not exist and becomes 03:30 EDT (07:30 UTC).
    assert_eq!(ny.from_local(at((2026, 3, 8), 2, 30)), at((2026, 3, 8), 7, 30));
    // Fall back: 01:30 happens twice; the first (EDT, 05:30 UTC) wins.
    assert_eq!(ny.from_local(at((2026, 11, 1), 1, 30)), at((2026, 11, 1), 5, 30));
    assert_eq!(ny.from_local(at((2026, 11, 27), 9, 0)), at((2026, 11, 27), 14, 0));
}

fn tzif_v2(transitions: &[(i64, u8)], types: &[(i32, bool)], footer: &str) -> Vec<u8> {
    let header = |time: usize, typ: usize, chars: usize| {
        let mut h = b"TZif2".to_vec();
        h.extend([0u8; 15]);
        for c in [0, 0, 0, time, typ, chars] {
            h.extend((c as u32).to_be_bytes());
        }
        h
    };
    let mut b = header(0, 1, 1);
    b.extend([0, 0, 0, 0, 0, 0, 0]);
    b.extend(header(transitions.len(), types.len(), 1));
    transitions.iter().for_each(|(t, _)| b.extend(t.to_be_bytes()));
    transitions.iter().for_each(|(_, i)| b.push(*i));
    for (off, dst) in types {
        b.extend(off.to_be_bytes());
        b.extend([*dst as u8, 0]);
    }
    b.push(0);
    b.extend(format!("\n{footer}\n").bytes());
    b
}

#[test]
fn tzif_transitions_then_footer() {
    let first = at((2007, 3, 11), 7, 0);
    let second = at((2007, 11, 4), 6, 0);
    let bytes = tzif_v2(&[(first, 1), (second, 0)], &[(-5 * 3600, false), (-4 * 3600, true)], NY_POSIX);
    let zone = Zone::from_tzif(&bytes).unwrap();
    assert_eq!(zone.offset_at(first - 1), -5 * 3600, "type 0 before the first transition");
    assert_eq!(zone.offset_at(first), -4 * 3600);
    assert_eq!(zone.offset_at(second), -5 * 3600);
    assert_eq!(zone.offset_at(at((2030, 7, 1), 12, 0)), -4 * 3600, "the footer after the table");
    assert!(Zone::from_tzif(b"TZif2 truncated").is_none());
    assert!(Zone::from_tzif(b"not a tzif file at all, really not, no no no no").is_none());
}

const VTZ_NY: &str = "BEGIN:VTIMEZONE\r\nTZID:Eastern Standard Time\r\n\
    BEGIN:STANDARD\r\nDTSTART:16011104T020000\r\nRRULE:FREQ=YEARLY;BYDAY=1SU;BYMONTH=11\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nEND:STANDARD\r\n\
    BEGIN:DAYLIGHT\r\nDTSTART:16010311T020000\r\nRRULE:FREQ=YEARLY;BYDAY=2SU;BYMONTH=3\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\nEND:DAYLIGHT\r\n\
    END:VTIMEZONE\r\n";

#[test]
fn vtimezone_observances() {
    let (_, tzs) = parse_calendar(VTZ_NY);
    assert_eq!(tzs[0].0, "Eastern Standard Time");
    let zone = Zone::from_vtimezone(&tzs[0].1, 2100).unwrap();
    assert_eq!(zone.offset_at(at((2026, 1, 15), 12, 0)), -5 * 3600);
    assert_eq!(zone.offset_at(at((2026, 7, 15), 12, 0)), -4 * 3600);
    assert_eq!(zone.offset_at(at((2026, 3, 8), 7, 0)), -4 * 3600);
    assert_eq!(zone.offset_at(at((2026, 3, 8), 7, 0) - 1), -5 * 3600);
}

fn starts(rule: &str, start: i64, from: i64, to: i64) -> Vec<Date> {
    let rule = RRule::parse(rule).unwrap();
    let until = rule.until.as_ref().map(|u| match u {
        Time::Date(d) => wall(*d, DAY - 1),
        Time::Utc(w) | Time::Floating(w) | Time::Zoned(w, _) => *w,
    });
    rrule_starts(&rule, start, until, from, to).into_iter().map(date_of).collect()
}

#[test]
fn daily_count_and_interval() {
    let s = at((2026, 11, 27), 9, 0);
    let far = at((2030, 1, 1), 0, 0);
    assert_eq!(starts("FREQ=DAILY;COUNT=3", s, s, far), vec![(2026, 11, 27), (2026, 11, 28), (2026, 11, 29)]);
    assert_eq!(starts("FREQ=DAILY;INTERVAL=10;COUNT=3", s, s, far), vec![(2026, 11, 27), (2026, 12, 7), (2026, 12, 17)]);
    // COUNT still counts the occurrences before the window.
    assert_eq!(starts("FREQ=DAILY;COUNT=5", s, at((2026, 11, 30), 0, 0), far), vec![(2026, 11, 30), (2026, 12, 1)]);
    assert_eq!(starts("FREQ=DAILY;UNTIL=20261129", s, s, far).len(), 3, "a date UNTIL is inclusive");
}

#[test]
fn weekly_byday_until_and_wkst() {
    let s = at((2026, 11, 2), 18, 30);
    let far = at((2030, 1, 1), 0, 0);
    assert_eq!(
        starts("FREQ=WEEKLY;BYDAY=MO,WE,FR;UNTIL=20261109T235959Z", s, s, far),
        vec![(2026, 11, 2), (2026, 11, 4), (2026, 11, 6), (2026, 11, 9)]
    );
    // RFC 5545's WKST example: the same rule gives different sets for WKST=MO and SU.
    let s = at((1997, 8, 5), 9, 0);
    assert_eq!(
        starts("FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO", s, s, far),
        vec![(1997, 8, 5), (1997, 8, 10), (1997, 8, 19), (1997, 8, 24)]
    );
    assert_eq!(
        starts("FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=SU", s, s, far),
        vec![(1997, 8, 5), (1997, 8, 17), (1997, 8, 19), (1997, 8, 31)]
    );
}

#[test]
fn weekly_without_count_skips_ahead() {
    let s = at((2010, 1, 4), 10, 0);
    let from = at((2026, 11, 23), 0, 0);
    let got = starts("FREQ=WEEKLY", s, from, at((2026, 12, 7), 0, 0));
    assert_eq!(got, vec![(2026, 11, 23), (2026, 11, 30)]);
}

#[test]
fn monthly_and_yearly_rules() {
    let far = at((2030, 1, 1), 0, 0);
    let s = at((2026, 1, 30), 16, 0);
    assert_eq!(starts("FREQ=MONTHLY;BYDAY=-1FR;COUNT=3", s, s, far), vec![(2026, 1, 30), (2026, 2, 27), (2026, 3, 27)]);
    assert_eq!(starts("FREQ=MONTHLY;COUNT=3", s, s, far), vec![(2026, 1, 30), (2026, 3, 30), (2026, 4, 30)], "no February 30");
    let s = at((2026, 1, 30), 9, 0);
    assert_eq!(
        starts("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=3", s, s, far),
        vec![(2026, 1, 30), (2026, 2, 27), (2026, 3, 31)]
    );
    assert_eq!(starts("FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=2", at((2026, 2, 28), 9, 0), 0, far), vec![(2026, 2, 28), (2026, 3, 31)]);
    let s = at((2024, 2, 29), 0, 0);
    assert_eq!(starts("FREQ=YEARLY;COUNT=2", s, s, at((2040, 1, 1), 0, 0)), vec![(2024, 2, 29), (2028, 2, 29)]);
    let s = at((2026, 11, 26), 12, 0);
    assert_eq!(starts("FREQ=YEARLY;BYMONTH=11;BYDAY=4TH;COUNT=2", s, s, far), vec![(2026, 11, 26), (2027, 11, 25)]);
    assert_eq!(RRule::parse("FREQ=YEARLY;BYWEEKNO=20").unwrap().unsupported, vec!["BYWEEKNO"]);
    assert_eq!(starts("FREQ=YEARLY;BYWEEKNO=20", s, s, far), vec![(2026, 11, 26)], "unsupported parts give DTSTART only");
    assert!(RRule::parse("INTERVAL=2").is_none());
}

#[test]
fn a_month_without_the_bymonthday_is_skipped() {
    let far = at((2030, 1, 1), 0, 0);
    let s = at((2022, 9, 7), 9, 0);
    assert_eq!(
        starts("FREQ=MONTHLY;BYMONTHDAY=29;COUNT=7", s, at((2022, 12, 1), 0, 0), far),
        vec![(2022, 12, 29), (2023, 1, 29), (2023, 3, 29)],
        "not February 7, the day the series began"
    );
    let s = at((2026, 7, 31), 9, 0);
    assert_eq!(
        starts("FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=31;COUNT=3", s, s, far),
        vec![(2026, 7, 31), (2027, 12, 31), (2028, 3, 31)],
        "not every Friday of a shorter month"
    );
}

fn local_eat() -> Zone {
    Zone::fixed(3 * 3600)
}

#[test]
fn exdate_rdate_and_detached_instances() {
    let text = "BEGIN:VCALENDAR\r\n\
        BEGIN:VEVENT\r\nUID:standup\r\nDTSTART:20261123T060000Z\r\nDTEND:20261123T061500Z\r\nSUMMARY:Standup\r\n\
        RRULE:FREQ=DAILY;COUNT=7\r\nEXDATE:20261125T060000Z\r\nRDATE:20261201T060000Z\r\nEND:VEVENT\r\n\
        BEGIN:VEVENT\r\nUID:standup\r\nRECURRENCE-ID:20261126T060000Z\r\nDTSTART:20261126T070000Z\r\nDTEND:20261126T071500Z\r\nSUMMARY:Standup (late)\r\nEND:VEVENT\r\n\
        BEGIN:VEVENT\r\nUID:standup\r\nRECURRENCE-ID:20261127T060000Z\r\nDTSTART:20261127T060000Z\r\nSTATUS:CANCELLED\r\nEND:VEVENT\r\n\
        END:VCALENDAR\r\n";
    let (events, _) = parse_calendar(text);
    assert_eq!(events[1].rid, "20261126T060000Z");
    let local = local_eat();
    let occ = expand(&events, &HashMap::new(), &local, at((2026, 11, 1), 0, 0), at((2026, 12, 31), 0, 0));
    let got: Vec<(Date, String, &str)> = occ.iter().map(|o| (date_of(o.start), hm(o.start), events[o.index].summary.as_str())).collect();
    assert_eq!(
        got,
        vec![
            ((2026, 11, 23), "09:00".into(), "Standup"),
            ((2026, 11, 24), "09:00".into(), "Standup"),
            ((2026, 11, 26), "10:00".into(), "Standup (late)"),
            ((2026, 11, 28), "09:00".into(), "Standup"),
            ((2026, 11, 29), "09:00".into(), "Standup"),
            ((2026, 12, 1), "09:00".into(), "Standup"),
        ]
    );
    assert_eq!(occ[0].end - occ[0].start, 900);
}

#[test]
fn zoned_events_convert_to_local_across_dst() {
    let ev = event(
        "BEGIN:VEVENT\r\nUID:z\r\nDTSTART;TZID=America/New_York:20261020T090000\r\nDTEND;TZID=America/New_York:20261020T100000\r\n\
         RRULE:FREQ=WEEKLY;COUNT=4\r\nSUMMARY:Sync\r\nEND:VEVENT\r\n",
    );
    let z = zones(&[("America/New_York", Zone::from_posix(NY_POSIX).unwrap())]);
    let occ = expand(std::slice::from_ref(&ev), &z, &local_eat(), at((2026, 10, 1), 0, 0), at((2026, 12, 1), 0, 0));
    let got: Vec<String> = occ.iter().map(|o| format!("{:?} {}-{}", date_of(o.start), hm(o.start), hm(o.end))).collect();
    assert_eq!(
        got,
        vec![
            "(2026, 10, 20) 16:00-17:00",
            "(2026, 10, 27) 16:00-17:00",
            "(2026, 11, 3) 17:00-18:00",
            "(2026, 11, 10) 17:00-18:00",
        ],
        "09:00 New York stays 09:00 there; Nairobi sees it shift when New York leaves DST"
    );
}

#[test]
fn exdate_in_the_events_zone() {
    let ev = event(
        "BEGIN:VEVENT\r\nUID:z\r\nDTSTART;TZID=Europe/Berlin:20261123T090000\r\nRRULE:FREQ=DAILY;COUNT=3\r\n\
         EXDATE;TZID=Europe/Berlin:20261124T090000\r\nEND:VEVENT\r\n",
    );
    let z = zones(&[("Europe/Berlin", Zone::from_posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap())]);
    let occ = expand(std::slice::from_ref(&ev), &z, &Zone::utc(), at((2026, 11, 1), 0, 0), at((2026, 12, 1), 0, 0));
    let got: Vec<(Date, String)> = occ.iter().map(|o| (date_of(o.start), hm(o.start))).collect();
    assert_eq!(got, vec![((2026, 11, 23), "08:00".into()), ((2026, 11, 25), "08:00".into())]);
}

#[test]
fn floating_utc_and_all_day() {
    let local = local_eat();
    let (events, _) = parse_calendar(
        "BEGIN:VEVENT\r\nUID:f\r\nDTSTART:20261127T183000\r\nDURATION:PT30M\r\nEND:VEVENT\r\n\
         BEGIN:VEVENT\r\nUID:u\r\nDTSTART:20261127T120000Z\r\nEND:VEVENT\r\n\
         BEGIN:VEVENT\r\nUID:a\r\nDTSTART;VALUE=DATE:20261128\r\nDTEND;VALUE=DATE:20261130\r\nEND:VEVENT\r\n\
         BEGIN:VEVENT\r\nUID:b\r\nDTSTART;VALUE=DATE:20261202\r\nRRULE:FREQ=WEEKLY;COUNT=2\r\nEND:VEVENT\r\n\
         BEGIN:VEVENT\r\nUID:unknown\r\nDTSTART;TZID=Mars/Olympus:20261127T080000\r\nEND:VEVENT\r\n",
    );
    let occ = expand(&events, &HashMap::new(), &local, at((2026, 11, 1), 0, 0), at((2027, 1, 1), 0, 0));
    let by = |uid: &str| occ.iter().filter(|o| events[o.index].uid == uid).copied().collect::<Vec<_>>();
    assert_eq!(by("f")[0].start, at((2026, 11, 27), 18, 30), "floating keeps its wall time");
    assert_eq!(by("f")[0].end - by("f")[0].start, 1800);
    assert_eq!(by("u")[0].start, at((2026, 11, 27), 15, 0), "UTC 12:00 is 15:00 at +3");
    let a = by("a")[0];
    assert!(a.all_day);
    assert_eq!((date_of(a.start), date_of(a.end)), ((2026, 11, 28), (2026, 11, 30)));
    let b: Vec<Date> = by("b").iter().map(|o| date_of(o.start)).collect();
    assert_eq!(b, vec![(2026, 12, 2), (2026, 12, 9)]);
    assert_eq!(by("b")[0].end - by("b")[0].start, DAY, "an all-day event without DTEND lasts one day");
    assert_eq!(by("unknown")[0].start, at((2026, 11, 27), 8, 0), "an unresolved TZID is floating");
}

#[test]
fn window_filtering_keeps_overlaps() {
    let ev = event("BEGIN:VEVENT\r\nUID:x\r\nDTSTART:20261130T200000Z\r\nDTEND:20261201T020000Z\r\nEND:VEVENT\r\n");
    let local = Zone::utc();
    assert_eq!(expand(std::slice::from_ref(&ev), &HashMap::new(), &local, at((2026, 12, 1), 0, 0), at((2026, 12, 2), 0, 0)).len(), 1);
    assert!(expand(std::slice::from_ref(&ev), &HashMap::new(), &local, at((2026, 12, 2), 0, 0), at((2026, 12, 3), 0, 0)).is_empty());
}
