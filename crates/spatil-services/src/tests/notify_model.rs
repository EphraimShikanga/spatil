use super::*;

fn at(min: u64) -> Stamp {
    let total = 9 * 60 + min;
    Stamp { unix_ms: 1_700_000_000_000 + min * 60_000, date: (2026, 11, 27), hour: (total / 60) as u32, minute: (total % 60) as u32 }
}

fn note(id: u32, app: &str, min: u64) -> Notification {
    Notification::new(id, app, &format!("{app} {id}"), at(min))
}

fn s(text: &str, bold: bool, italic: bool) -> Span {
    Span { text: text.to_string(), bold, italic }
}

fn acts(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(k, l)| (k.to_string(), l.to_string())).collect()
}

#[test]
fn markup_bold_italic_become_runs() {
    assert_eq!(
        parse_markup("Hi <b>Wanjiru</b>, <i>see <b>this</b></i>."),
        vec![s("Hi ", false, false), s("Wanjiru", true, false), s(", ", false, false), s("see ", false, true), s("this", true, true), s(".", false, false)]
    );
}

#[test]
fn markup_strips_other_tags_and_decodes_entities() {
    assert_eq!(
        plain(&parse_markup(r#"<a href="x">link</a> <u>u</u><img src="a.png" alt="pic"/> &amp; &lt;3 &#233;&#x41;"#)),
        "link u & <3 éA"
    );
    assert_eq!(plain(&parse_markup("a < b && c &bogus; d")), "a < b && c &bogus; d");
    assert_eq!(parse_markup("<B>loud</B> quiet"), vec![s("loud", true, false), s(" quiet", false, false)]);
    assert_eq!(parse_markup("</b>stray"), vec![s("stray", false, false)]);
    assert_eq!(parse_markup(""), vec![]);
}

#[test]
fn relative_time_buckets() {
    assert_eq!(relative_time(&at(0), &at(0)), "now");
    assert_eq!(relative_time(&at(0), &Stamp { unix_ms: at(0).unix_ms + 59_999, ..at(0) }), "now");
    assert_eq!(relative_time(&at(0), &at(1)), "1 min");
    assert_eq!(relative_time(&at(0), &at(59)), "59 min");
    assert_eq!(relative_time(&at(3), &at(63)), "09:03");
    assert_eq!(relative_time(&at(5), &at(4)), "now", "a clock step backwards reads as now");
}

#[test]
fn actions_layout_primary_secondary_max_three_no_default() {
    let (buttons, default) = layout_actions(&acts(&[("default", "Open"), ("reply", "Reply"), ("later", "Tonight"), ("mute", "Mute"), ("x", "Extra")]));
    assert!(default);
    assert_eq!(buttons.iter().map(|b| b.label.as_str()).collect::<Vec<_>>(), ["Reply", "Tonight", "Mute"]);
    let (buttons, default) = layout_actions(&acts(&[("ok", "")]));
    assert!(!default);
    assert_eq!(buttons[0].label, "ok", "an empty label falls back to the key");
    let flat: Vec<String> = ["a", "A", "b"].iter().map(|v| v.to_string()).collect();
    assert_eq!(pair_actions(&flat), acts(&[("a", "A")]));
}

#[test]
fn arrivals_banner_focus_and_critical() {
    let mut m = NotifyModel::default();
    assert_eq!(m.notify(note(1, "Messages", 0), false), Arrival::Banner { id: 1, hold_ms: 4000.0 });
    assert_eq!(m.notify(note(2, "Messages", 0), true), Arrival::Collected { id: 2 }, "Focus collects silently");
    let critical = Notification { urgency: Urgency::Critical, ..note(3, "System", 0) };
    assert_eq!(m.notify(critical, true), Arrival::Banner { id: 3, hold_ms: 10_000.0 }, "critical breaks Focus");
    assert_eq!(m.unread(), 3);
    assert!(m.dot(Some(3)));
    assert!(takes_banner(Some(Urgency::Normal), Urgency::Normal));
    assert!(!takes_banner(Some(Urgency::Critical), Urgency::Normal));
    assert!(takes_banner(Some(Urgency::Critical), Urgency::Critical));
}

#[test]
fn the_dot_waits_for_the_banner_to_fold() {
    let mut m = NotifyModel::default();
    m.notify(note(1, "Messages", 0), false);
    assert!(!m.dot(Some(1)), "the only unread one is on the banner");
    assert!(m.dot(None), "folded: the dot shows");
    m.notify(note(2, "Messages", 1), true);
    assert_eq!((m.waiting(Some(1)), m.waiting(None)), (1, 2));
}

#[test]
fn replaces_id_updates_in_place() {
    let mut m = NotifyModel::default();
    m.notify(note(1, "Downloads", 0), false);
    m.notify(note(2, "Messages", 1), false);
    let update = Notification { summary: "50%".into(), ..note(1, "Downloads", 5) };
    assert_eq!(m.notify(update, false), Arrival::Updated { id: 1 });
    assert_eq!(m.cards.len(), 2);
    assert_eq!((m.cards[1].id, m.cards[1].summary.as_str()), (1, "50%"), "keeps its place");
    assert_eq!(m.cards[1].arrived, at(0), "keeps its arrival time");
    m.opened();
    m.closed(&at(6));
    let update = Notification { summary: "done".into(), ..note(1, "Downloads", 7) };
    assert_eq!(m.notify(update, false), Arrival::Updated { id: 1 });
    assert!(m.cards.is_empty(), "an Earlier item is updated where it is");
    assert_eq!(m.earlier.iter().find(|n| n.id == 1).unwrap().summary, "done");
}

#[test]
fn seen_and_earlier_transitions() {
    let mut m = NotifyModel::default();
    m.notify(note(1, "A", 0), false);
    m.notify(note(2, "B", 1), false);
    m.opened();
    assert_eq!(m.unread(), 0, "opening marks seen");
    assert!(!m.dot(None));
    assert!(m.view(&at(2)).iter().all(|c| c.unread), "drawn at the unread weight while open");
    assert_eq!(m.notify(note(3, "C", 2), false), Arrival::Collected { id: 3 }, "no banner while Alerts is open");
    assert!(m.cards[0].seen);
    assert_eq!(m.closed(&at(3)), Vec::<u32>::new());
    assert!(m.cards.is_empty());
    assert_eq!(m.earlier.iter().map(|n| n.id).collect::<Vec<_>>(), [3, 2, 1], "newest first");
    m.notify(note(4, "D", 4), false);
    assert_eq!(m.cards.len(), 1);
    let rows = m.earlier_rows(&at(70));
    assert_eq!((rows[2].text.as_str(), rows[2].when.as_str()), ("A 1", "09:00"));
}

#[test]
fn earlier_keeps_today_and_twenty() {
    let mut m = NotifyModel::default();
    let yesterday = Stamp { date: (2026, 11, 26), ..at(0) };
    m.earlier.push(Notification::new(100, "Old", "old", yesterday));
    for id in 1..=25 {
        m.notify(note(id, "A", id as u64), false);
    }
    m.opened();
    let gone = m.closed(&at(30));
    assert_eq!(m.earlier.len(), EARLIER_MAX);
    assert_eq!(m.earlier[0].id, 25);
    assert_eq!(gone, [100, 5, 4, 3, 2, 1]);
}

#[test]
fn prune_alone_rolls_earlier_over_at_midnight() {
    let mut m = NotifyModel::default();
    m.notify(note(1, "A", 0), false);
    m.opened();
    m.closed(&at(1));
    m.notify(note(2, "B", 2), false);
    assert_eq!(m.prune(&at(3)), Vec::<u32>::new(), "same day keeps everything");
    let tomorrow = Stamp { date: (2026, 11, 28), ..at(0) };
    assert_eq!(m.prune(&tomorrow), [1], "only Earlier rolls over; cards stay");
    assert!(m.earlier.is_empty());
    assert_eq!(m.cards.len(), 1);
}

#[test]
fn clear_all_closes_both_lists() {
    let mut m = NotifyModel::default();
    m.notify(note(1, "A", 0), false);
    m.opened();
    m.closed(&at(1));
    m.notify(note(2, "B", 2), false);
    let mut ids = m.clear_all();
    ids.sort();
    assert_eq!(ids, [1, 2]);
    assert!(m.is_empty());
}

#[test]
fn invoking_closes_unless_resident() {
    let mut m = NotifyModel::default();
    m.notify(Notification { actions: acts(&[("default", ""), ("reply", "Reply")]), ..note(1, "Chat", 0) }, false);
    m.notify(Notification { actions: acts(&[("pause", "Pause")]), resident: true, ..note(2, "Music", 0) }, false);
    assert_eq!(m.invoke(1, "nope"), None, "unknown keys are ignored");
    assert_eq!(m.invoke(2, "pause"), Some(Invocation { id: 2, key: "pause".into(), close: false }));
    assert!(m.get(2).is_some(), "resident stays");
    assert_eq!(m.click_body(2), None, "no default: a body click does nothing");
    assert_eq!(m.click_body(1), Some(Invocation { id: 1, key: "default".into(), close: true }));
    assert!(m.get(1).is_none());
}

#[test]
fn close_notification_removes_silently() {
    let mut m = NotifyModel::default();
    m.notify(note(1, "A", 0), false);
    assert!(m.remove(1));
    assert!(!m.remove(1));
    assert_eq!(m.unread(), 0);
}

#[test]
fn transient_expiry_only_with_the_hint_and_never_before_the_banner() {
    let mut m = NotifyModel::default();
    m.notify(Notification { expire_timeout: 1000, ..note(1, "Plain", 0) }, false);
    m.notify(Notification { expire_timeout: 1000, transient: true, ..note(2, "Short", 0) }, false);
    m.notify(Notification { expire_timeout: 8000, transient: true, ..note(3, "Long", 0) }, false);
    m.notify(Notification { expire_timeout: -1, transient: true, urgency: Urgency::Critical, ..note(4, "Crit", 0) }, false);
    m.notify(Notification { expire_timeout: 0, transient: true, ..note(5, "Never", 0) }, false);
    let t0 = at(0).unix_ms;
    assert_eq!(m.next_deadline(), Some(t0 + 4000));
    assert_eq!(m.expire(t0 + 3999), Vec::<u32>::new(), "1s timeout still waits for the 4s banner");
    assert_eq!(m.expire(t0 + 4000), [2]);
    assert_eq!(m.expire(t0 + 8000), [3]);
    assert_eq!(m.expire(t0 + 10_000), [4]);
    assert_eq!(m.expire(t0 + 3_600_000), Vec::<u32>::new());
    assert_eq!(m.cards.iter().map(|n| n.id).collect::<Vec<_>>(), [5, 1]);
    assert_eq!(m.next_deadline(), None);
}

#[test]
fn same_app_stacks_newest_on_top() {
    let mut m = NotifyModel::default();
    m.notify(note(1, "Downloads", 0), false);
    m.notify(note(2, "Messages", 1), false);
    m.notify(note(3, "Downloads", 2), false);
    m.notify(Notification { actions: acts(&[("open", "Open")]), ..note(4, "Downloads", 3) }, false);
    let view = m.view(&at(15));
    assert_eq!(view.len(), 2);
    let stack = &view[0];
    assert_eq!((stack.id, stack.title.as_str(), stack.when.as_str()), (4, "Downloads 4", "12 min"));
    assert_eq!(stack.stacked.iter().map(|c| c.id).collect::<Vec<_>>(), [3, 1]);
    assert_eq!(plain(&stack.body), "and 2 more");
    assert!(stack.buttons.is_empty(), "a collapsed stack draws no buttons");
    assert_eq!(view[1].id, 2);
    m.expand("downloads");
    let view = m.view(&at(15));
    assert_eq!(view.iter().map(|c| c.id).collect::<Vec<_>>(), [4, 3, 2, 1]);
    assert_eq!(view[0].buttons.len(), 1);
    m.opened();
    m.closed(&at(16));
    assert!(m.expanded.is_empty(), "stacks collapse again on close");
}

#[test]
fn a_single_card_is_not_a_stack() {
    let mut m = NotifyModel::default();
    m.notify(Notification { body: parse_markup("<b>hi</b>"), ..note(1, "Messages", 0) }, false);
    let view = m.view(&at(0));
    assert!(view[0].stacked.is_empty());
    assert_eq!(view[0].body, vec![s("hi", true, false)]);
    assert_eq!(view[0].when, "now");
}

#[test]
fn urgency_bytes() {
    assert_eq!(Urgency::from_byte(0), Urgency::Low);
    assert_eq!(Urgency::from_byte(1), Urgency::Normal);
    assert_eq!(Urgency::from_byte(2), Urgency::Critical);
    assert_eq!(Urgency::from_byte(9), Urgency::Normal);
}

#[test]
fn stamps_carry_local_fields() {
    let s = Stamp::at(0);
    assert!(s.hour < 24 && s.minute < 60);
    assert!(Stamp::now().date.0 >= 2024);
}
