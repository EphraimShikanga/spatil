//! What things were called before: a file or a script with an old name goes on working.

use toml::{Table, Value};

/// Tables of the config and of the saved state: where, the old key, the new one.
const KEYS: &[(&str, &str, &str)] = &[
    ("shell", "familiar_enabled", "orb_enabled"),
    ("shell", "familiar_corner", "orb_corner"),
    ("shell", "familiar_size", "orb_size"),
    ("shell", "familiar_margin", "orb_margin"),
    ("shell", "familiar_color", "orb_color"),
    ("shell", "familiar_clock", "orb_clock"),
    ("shell", "familiar_accent", "accent"),
    ("shell", "familiar_output", "orb_output"),
];

const ACTIONS: &[(&str, &str)] = &[("familiar", "agent")];

const COMMANDS: &[(&str, &str)] = &[
    ("familiar_notification", "notification"),
    ("familiar_session", "session"),
    ("familiar_privacy", "privacy"),
    ("familiar_focus", "focus_mode"),
    ("familiar_alerts", "alerts"),
    ("familiar_demo_alert", "demo_alert"),
];

fn now<'a>(names: &'static [(&'static str, &'static str)], name: &'a str) -> &'a str {
    names.iter().find(|(old, _)| *old == name).map_or(name, |(_, new)| new)
}

/// The action `name` means today.
pub fn action(name: &str) -> &str {
    now(ACTIONS, name)
}

/// The IPC command `name` means today.
pub fn command(name: &str) -> &str {
    now(COMMANDS, name)
}

/// What the key at `path` was called before.
pub(crate) fn before(path: &[&str]) -> Option<&'static str> {
    let [table, key] = path else { return None };
    KEYS.iter().find(|(t, _, new)| t == table && new == key).map(|(_, old, _)| *old)
}

/// Gives every old key of one file its new name; what to say about it. With both there, the new one counts.
pub(crate) fn rename(file: &mut Table) -> Vec<String> {
    let (mut renamed, mut both) = (Vec::new(), Vec::new());
    for (name, old, new) in KEYS {
        let Some(table) = file.get_mut(*name).and_then(Value::as_table_mut) else { continue };
        let Some(value) = table.remove(*old) else { continue };
        if table.contains_key(*new) {
            both.push(format!("[{name}] {old} is not read, since {new}, its new name, is there too"));
        } else {
            table.insert(new.to_string(), value);
            renamed.push(format!("[{name}] {old} is now {new}"));
        }
    }
    if !renamed.is_empty() {
        both.insert(0, format!("old names still work, so there is nothing you have to do: {}", renamed.join(", ")));
    }
    both
}

#[cfg(test)]
#[path = "tests/old_names.rs"]
mod tests;
