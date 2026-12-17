//! Edits single keys of spatil.toml in place, keeping comments and layout (`toml_edit`).

use toml_edit::{DocumentMut, Item, Table};

pub use toml_edit::Value;

/// Sets `path` (table names, then the key) to `value` in `text`, creating tables as needed.
pub fn set(text: &str, path: &[&str], value: Value) -> Result<String, toml_edit::TomlError> {
    let mut doc: DocumentMut = text.parse()?;
    let (key, tables) = path.split_last().expect("a key path");
    let mut table: &mut Table = doc.as_table_mut();
    for name in tables {
        if !table.contains_key(name) {
            let mut t = Table::new();
            t.set_implicit(true);
            table.insert(name, Item::Table(t));
        }
        table = table[name].as_table_mut().expect("a table at this path");
    }
    match table.get_mut(key).and_then(|i| i.as_value_mut()) {
        // Keep the old value's decor (the trailing comment on its line).
        Some(old) => {
            let decor = old.decor().clone();
            *old = value;
            *old.decor_mut() = decor;
        }
        None => {
            table.insert(key, Item::Value(value));
        }
    }
    Ok(doc.to_string())
}

pub fn set_in_file(file: &std::path::Path, path: &[&str], value: Value) -> Result<(), String> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let out = set(&text, path, value).map_err(|e| e.to_string())?;
    std::fs::write(file, out).map_err(|e| e.to_string())?;
    tracing::info!("settings: {} written", path.join("."));
    Ok(())
}

#[cfg(test)]
#[path = "tests/edit.rs"]
mod tests;
