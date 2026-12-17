use std::collections::HashMap;

use serde::Deserialize;
use zbus::proxy;
use zbus::zvariant::{OwnedValue, Type, Value};

pub const MAX_DEPTH: usize = 6;
pub const MAX_ITEMS: usize = 200;

pub const WANTED_PROPERTIES: &[&str] = &[
    "label",
    "enabled",
    "visible",
    "type",
    "toggle-type",
    "toggle-state",
    "children-display",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbusToggle {
    Checkmark(bool),
    Radio(bool),
}

#[derive(Debug, Clone)]
pub struct DbusMenuNode {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub separator: bool,
    pub toggle: Option<DbusToggle>,
    pub submenu: bool,
    pub children: Vec<DbusMenuNode>,
}

impl Default for DbusMenuNode {
    fn default() -> Self {
        Self {
            id: 0,
            label: String::new(),
            enabled: true,
            separator: false,
            toggle: None,
            submenu: false,
            children: Vec::new(),
        }
    }
}

#[derive(Debug, Deserialize, Type)]
pub struct RawNode(pub i32, pub HashMap<String, OwnedValue>, pub Vec<OwnedValue>);

#[proxy(interface = "com.canonical.dbusmenu", assume_defaults = false)]
pub trait DBusMenu {
    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: &[&str],
    ) -> zbus::Result<(u32, RawNode)>;

    fn event(
        &self,
        id: i32,
        event_id: &str,
        data: &Value<'_>,
        timestamp: u32,
    ) -> zbus::Result<()>;

    fn about_to_show(&self, id: i32) -> zbus::Result<bool>;

    #[zbus(signal)]
    fn layout_updated(&self, revision: u32, parent: i32) -> zbus::Result<()>;

    #[zbus(signal)]
    fn items_properties_updated(&self) -> zbus::Result<()>;
}

/// `_` marks the mnemonic and `__` is a literal underscore; neither is drawn.
pub fn strip_mnemonics(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '_' {
            out.push(ch);
            continue;
        }
        if chars.peek() == Some(&'_') {
            chars.next();
            out.push('_');
        }
    }
    out
}

/// Property dictionaries are `a{sv}`, so every value arrives boxed in a variant.
fn unwrap<'a>(value: &'a Value<'a>) -> &'a Value<'a> {
    match value {
        Value::Value(inner) => unwrap(inner),
        other => other,
    }
}

fn as_bool(value: &Value<'_>) -> Option<bool> {
    match unwrap(value) {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

fn as_str(value: &Value<'_>) -> Option<String> {
    match unwrap(value) {
        Value::Str(s) => Some(s.to_string()),
        _ => None,
    }
}

fn as_i32(value: &Value<'_>) -> Option<i32> {
    match unwrap(value) {
        Value::I32(v) => Some(*v),
        Value::U32(v) => Some(*v as i32),
        Value::I16(v) => Some(*v as i32),
        Value::I64(v) => i32::try_from(*v).ok(),
        _ => None,
    }
}

fn node_from_parts(
    id: i32,
    properties: &HashMap<String, OwnedValue>,
    children: Vec<DbusMenuNode>,
) -> DbusMenuNode {
    let get = |key: &str| properties.get(key).map(|v| Value::from(v.clone()));
    let kind = get("type").and_then(|v| as_str(&v)).unwrap_or_default();
    let toggle_type = get("toggle-type").and_then(|v| as_str(&v)).unwrap_or_default();
    // -1 means indeterminate, which reads better as unchecked than as checked.
    let toggle_state = get("toggle-state").and_then(|v| as_i32(&v)).unwrap_or(-1);

    DbusMenuNode {
        id,
        label: crate::sanitize::sanitize(&strip_mnemonics(
            &get("label").and_then(|v| as_str(&v)).unwrap_or_default(),
        )),
        enabled: get("enabled").and_then(|v| as_bool(&v)).unwrap_or(true),
        separator: kind == "separator",
        toggle: match toggle_type.as_str() {
            "checkmark" => Some(DbusToggle::Checkmark(toggle_state == 1)),
            "radio" => Some(DbusToggle::Radio(toggle_state == 1)),
            _ => None,
        },
        submenu: get("children-display")
            .and_then(|v| as_str(&v))
            .map(|d| d == "submenu")
            .unwrap_or(false)
            || !children.is_empty(),
        children,
    }
}

/// Applications supply this tree, so depth and item count are both capped.
pub fn parse(raw: &RawNode) -> DbusMenuNode {
    let mut budget = MAX_ITEMS;
    let mut root = parse_raw(raw, 0, &mut budget);
    tidy(&mut root);
    root
}

/// Drops leading, trailing and repeated separators, which applications emit
/// freely because a hidden item between two of them leaves a double rule.
fn tidy(node: &mut DbusMenuNode) {
    let mut kept: Vec<DbusMenuNode> = Vec::with_capacity(node.children.len());
    for mut child in node.children.drain(..) {
        if child.separator {
            if kept.last().map(|prev| prev.separator).unwrap_or(true) {
                continue;
            }
            kept.push(child);
            continue;
        }
        tidy(&mut child);
        kept.push(child);
    }
    while kept.last().map(|last| last.separator).unwrap_or(false) {
        kept.pop();
    }
    node.children = kept;
}

fn parse_raw(raw: &RawNode, depth: usize, budget: &mut usize) -> DbusMenuNode {
    let children = if depth >= MAX_DEPTH {
        Vec::new()
    } else {
        raw.2
            .iter()
            .filter_map(|child| parse_value(child, depth + 1, budget))
            .collect()
    };
    node_from_parts(raw.0, &raw.1, children)
}

fn parse_value(value: &OwnedValue, depth: usize, budget: &mut usize) -> Option<DbusMenuNode> {
    if *budget == 0 {
        return None;
    }
    *budget -= 1;

    let value = Value::from(value.clone());
    let Value::Structure(structure) = unwrap(&value) else {
        return None;
    };
    let fields = structure.fields();
    if fields.len() < 3 {
        return None;
    }
    let id = as_i32(&fields[0])?;

    let mut properties: HashMap<String, OwnedValue> = HashMap::new();
    if let Value::Dict(dict) = unwrap(&fields[1]) {
        for (key, value) in dict.iter() {
            if let (Some(key), Ok(value)) = (as_str(key), OwnedValue::try_from(value.clone())) {
                properties.insert(key, value);
            }
        }
    }

    let mut children = Vec::new();
    if depth < MAX_DEPTH {
        if let Value::Array(array) = unwrap(&fields[2]) {
            for child in array.iter() {
                let Ok(child) = OwnedValue::try_from(child.clone()) else {
                    continue;
                };
                if let Some(node) = parse_value(&child, depth + 1, budget) {
                    children.push(node);
                }
            }
        }
    }

    // A hidden item is dropped outright rather than drawn disabled.
    let visible = properties
        .get("visible")
        .map(|v| as_bool(&Value::from(v.clone())).unwrap_or(true))
        .unwrap_or(true);
    if !visible {
        return None;
    }

    Some(node_from_parts(id, &properties, children))
}

#[cfg(test)]
#[path = "../tests/tray/menu.rs"]
mod tests;
