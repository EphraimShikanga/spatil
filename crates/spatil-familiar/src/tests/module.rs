use super::*;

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
