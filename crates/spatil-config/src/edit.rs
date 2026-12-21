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

/// Sets `key` in the `index`th `[[name]]` table; with no such table, appends one holding
/// `fresh` and then `key`. Text whose `name` is not an array of tables is left as it is.
pub fn set_in_array(
    text: &str,
    name: &str,
    index: Option<usize>,
    fresh: &[(&str, Value)],
    key: &str,
    value: Value,
) -> Result<String, toml_edit::TomlError> {
    let mut doc: DocumentMut = text.parse()?;
    if !doc.contains_key(name) {
        doc.insert(name, Item::ArrayOfTables(toml_edit::ArrayOfTables::new()));
    }
    let Some(tables) = doc[name].as_array_of_tables_mut() else {
        return Ok(text.to_string());
    };
    match index.and_then(|i| tables.get_mut(i)) {
        Some(table) => match table.get_mut(key).and_then(|i| i.as_value_mut()) {
            Some(old) => {
                let decor = old.decor().clone();
                *old = value;
                *old.decor_mut() = decor;
            }
            None => {
                table.insert(key, Item::Value(value));
            }
        },
        None => {
            let mut table = Table::new();
            for (k, v) in fresh {
                table.insert(k, Item::Value(v.clone()));
            }
            table.insert(key, Item::Value(value));
            tables.push(table);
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

pub fn set_in_file_array(
    file: &std::path::Path,
    name: &str,
    index: Option<usize>,
    fresh: &[(&str, Value)],
    key: &str,
    value: Value,
) -> Result<(), String> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let out = set_in_array(&text, name, index, fresh, key, value).map_err(|e| e.to_string())?;
    std::fs::write(file, out).map_err(|e| e.to_string())?;
    tracing::info!("settings: [[{name}]] {key} written");
    Ok(())
}

#[cfg(test)]
#[path = "tests/edit.rs"]
mod tests;
