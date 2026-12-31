use super::*;
use spatil_services::tray::TrayPixmap;

fn item(key: &str, status: TrayStatus) -> TrayItem {
    TrayItem {
        key: key.to_string(),
        bus: ":1.1".to_string(),
        owner: None,
        path: "/StatusNotifierItem".to_string(),
        id: "demo".to_string(),
        title: "Demo".to_string(),
        status,
        icon_name: "demo".to_string(),
        pixmap: None,
        menu: None,
        tooltip: String::new(),
    }
}

#[test]
fn a_discovery_asks_for_the_item_to_be_read() {
    let mut tray = Tray::default();
    let followup = tray.apply(TrayEvent::Discovered {
        bus: ":1.7".to_string(),
        path: "/StatusNotifierItem".to_string(),
    });
    assert!(matches!(followup, Some(TrayRequest::Refresh { .. })));
    assert_eq!(tray.items().len(), 0, "discovery alone adds nothing");
}

#[test]
fn an_update_adds_then_replaces_rather_than_duplicating() {
    let mut tray = Tray::default();
    tray.apply(TrayEvent::Updated(Box::new(item("a", TrayStatus::Active))));
    tray.apply(TrayEvent::Updated(Box::new(item("a", TrayStatus::NeedsAttention))));
    assert_eq!(tray.items().len(), 1);
    assert_eq!(tray.items()[0].status, TrayStatus::NeedsAttention);
}

#[test]
fn a_changed_icon_invalidates_the_cached_texture() {
    let mut tray = Tray::default();
    let mut first = item("a", TrayStatus::Active);
    first.pixmap = Some(TrayPixmap { width: 1, height: 1, bgra: vec![1, 2, 3, 4] });
    tray.apply(TrayEvent::Updated(Box::new(first.clone())));
    assert!(tray.stale_icons.is_empty(), "a first upload is not stale");

    let mut same = first.clone();
    same.title = "renamed".to_string();
    tray.apply(TrayEvent::Updated(Box::new(same)));
    assert!(tray.stale_icons.is_empty(), "an unchanged icon must not re-upload");

    let mut repainted = first.clone();
    repainted.pixmap = Some(TrayPixmap { width: 1, height: 1, bgra: vec![9, 9, 9, 9] });
    tray.apply(TrayEvent::Updated(Box::new(repainted)));
    assert_eq!(tray.stale_icons, vec!["a".to_string()]);
}

#[test]
fn a_change_signal_refreshes_by_unique_name_or_well_known_name() {
    let mut tray = Tray::default();
    let mut tracked = item("k", TrayStatus::Active);
    tracked.bus = "org.kde.StatusNotifierItem-9-1".to_string();
    tracked.owner = Some(":1.4".to_string());
    tray.apply(TrayEvent::Updated(Box::new(tracked)));

    assert!(
        tray.apply(TrayEvent::Changed(":1.4".to_string())).is_some(),
        "a signal arrives from the unique name, not the well-known one",
    );
    assert!(
        tray.apply(TrayEvent::Changed("org.kde.StatusNotifierItem-9-1".to_string())).is_some()
    );
    assert!(tray.apply(TrayEvent::Changed(":1.99".to_string())).is_none());
}

#[test]
fn passive_items_are_tracked_but_not_shown() {
    let mut tray = Tray::default();
    tray.apply(TrayEvent::Updated(Box::new(item("a", TrayStatus::Passive))));
    tray.apply(TrayEvent::Updated(Box::new(item("b", TrayStatus::Active))));
    assert_eq!(tray.items().len(), 2);
    assert_eq!(tray.visible_items().count(), 1);
}

#[test]
fn a_repeat_discovery_does_not_re_read_a_known_item() {
    let mut tray = Tray::default();
    let mut known = item("x", TrayStatus::Active);
    known.bus = ":1.9".to_string();
    known.key = ":1.9/StatusNotifierItem".to_string();
    tray.apply(TrayEvent::Updated(Box::new(known)));

    let followup = tray.apply(TrayEvent::Discovered {
        bus: ":1.9".to_string(),
        path: "/StatusNotifierItem".to_string(),
    });
    assert!(followup.is_none(), "we hear our own registration signal too");
}

#[test]
fn an_exiting_application_takes_its_items_with_it() {
    let mut tray = Tray::default();
    let mut a = item("a", TrayStatus::Active);
    a.bus = ":1.5".to_string();
    let mut b = item("b", TrayStatus::Active);
    b.bus = ":1.6".to_string();
    tray.apply(TrayEvent::Updated(Box::new(a)));
    tray.apply(TrayEvent::Updated(Box::new(b)));

    tray.apply(TrayEvent::OwnerLost(":1.5".to_string()));
    assert_eq!(tray.items().len(), 1);
    assert_eq!(tray.items()[0].bus, ":1.6");
}

#[test]
fn removal_drops_only_the_named_item() {
    let mut tray = Tray::default();
    tray.apply(TrayEvent::Updated(Box::new(item("a", TrayStatus::Active))));
    tray.apply(TrayEvent::Updated(Box::new(item("b", TrayStatus::Active))));
    tray.apply(TrayEvent::Removed("a".to_string()));
    assert_eq!(tray.items().len(), 1);
    assert_eq!(tray.items()[0].key, "b");
}

#[test]
fn losing_the_bus_clears_everything() {
    let mut tray = Tray::default();
    tray.apply(TrayEvent::Role(TrayRole::Owner));
    tray.apply(TrayEvent::Updated(Box::new(item("a", TrayStatus::Active))));
    tray.apply(TrayEvent::Unavailable);
    assert_eq!(tray.role, TrayRole::Unavailable);
    assert!(tray.items().is_empty());
}

#[test]
fn status_strings_parse_case_insensitively_and_default_to_active() {
    assert_eq!(TrayStatus::parse("Passive"), TrayStatus::Passive);
    assert_eq!(TrayStatus::parse("NeedsAttention"), TrayStatus::NeedsAttention);
    assert_eq!(TrayStatus::parse("Active"), TrayStatus::Active);
    assert_eq!(TrayStatus::parse("nonsense"), TrayStatus::Active);
}

#[test]
fn only_what_shows_counts_as_a_change() {
    let mut tray = Tray::default();
    let mut changed = |event| {
        tray.apply(event);
        std::mem::take(&mut tray.changed)
    };
    assert!(changed(TrayEvent::Updated(Box::new(item("a", TrayStatus::Active)))));
    assert!(!changed(TrayEvent::Updated(Box::new(item("a", TrayStatus::Active)))), "it says the same again");
    assert!(!changed(TrayEvent::OwnerLost(":1.999".into())), "some other program left the bus");
    assert!(changed(TrayEvent::Updated(Box::new(item("a", TrayStatus::NeedsAttention)))));
    let key = item("a", TrayStatus::Active).key;
    assert!(changed(TrayEvent::Removed(key.clone())));
    assert!(!changed(TrayEvent::Removed(key)));
}
