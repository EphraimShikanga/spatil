use super::*;

fn m(id: ModuleId) -> ModuleState {
    ModuleState::new(id)
}

#[test]
fn keys_are_distinct_across_kinds() {
    let keys = [
        ModuleId::Network.key(),
        ModuleId::Bluetooth.key(),
        ModuleId::Battery.key(),
        ModuleId::Audio.key(),
        ModuleId::Tray("network".to_string()).key(),
    ];
    let unique = keys.iter().collect::<std::collections::HashSet<_>>();
    assert_eq!(unique.len(), keys.len(), "a tray item must not collide with a module: {keys:?}");
}

#[test]
fn native_modules_lead_and_tray_items_follow() {
    let mut modules = vec![
        m(ModuleId::Tray("zzz".to_string())),
        m(ModuleId::Battery),
        m(ModuleId::Tray("aaa".to_string())),
        m(ModuleId::Network),
    ];
    order(&mut modules);
    let ids: Vec<_> = modules.iter().map(|m| m.id.clone()).collect();
    assert_eq!(
        ids,
        vec![
            ModuleId::Network,
            ModuleId::Battery,
            ModuleId::Tray("aaa".to_string()),
            ModuleId::Tray("zzz".to_string()),
        ],
    );
}

#[test]
fn ordering_is_stable_as_tray_items_come_and_go() {
    let mut with = vec![
        m(ModuleId::Tray("b".to_string())),
        m(ModuleId::Network),
        m(ModuleId::Tray("a".to_string())),
    ];
    order(&mut with);
    let before: Vec<_> = with.iter().map(|m| m.id.key()).collect();

    with.retain(|m| m.id != ModuleId::Tray("a".to_string()));
    order(&mut with);
    let after: Vec<_> = with.iter().map(|m| m.id.key()).collect();

    assert_eq!(before[0], "network");
    assert_eq!(after[0], "network", "a departing item must not move the others");
    assert_eq!(after[1], "tray:b");
}

#[test]
fn a_module_without_an_icon_is_not_drawable() {
    let mut module = m(ModuleId::Network);
    assert!(!module.drawable());
    module.icon = Some(Arc::new(TrayPixmap { width: 1, height: 1, bgra: vec![0; 4] }));
    assert!(module.drawable());
}
