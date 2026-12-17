//! `site-ref`: the website's generated reference, from the starter config and spatil-config.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};
use spatil_config::{Action, KeyCombo, SpatilConfig};

use crate::config_doc::{self, Block, Doc};

pub fn run(check: bool) -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let files = match generate() {
        Ok(files) => files,
        Err(err) => {
            eprintln!("site-ref: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut stale = Vec::new();
    for (path, text) in files {
        let path: PathBuf = root.join(path);
        let current = std::fs::read_to_string(&path).unwrap_or_default();
        if current == text {
            continue;
        }
        if check {
            stale.push(path.display().to_string());
        } else if let Err(err) = std::fs::create_dir_all(path.parent().unwrap())
            .and_then(|()| std::fs::write(&path, text))
        {
            eprintln!("site-ref: {}: {err}", path.display());
            return ExitCode::FAILURE;
        } else {
            println!("wrote {}", path.display());
        }
    }
    if stale.is_empty() {
        if check {
            println!("site reference is up to date");
        }
        ExitCode::SUCCESS
    } else {
        eprintln!("site reference is out of date; run `cargo xtask site-ref`:");
        for path in stale {
            eprintln!("  {path}");
        }
        ExitCode::FAILURE
    }
}

pub fn generate() -> Result<Vec<(&'static str, String)>, String> {
    let source = spatil_config::EXAMPLE_CONFIG;
    toml::from_str::<SpatilConfig>(source).map_err(|err| format!("assets/spatil.toml: {err}"))?;
    let doc = config_doc::parse(source)?;
    validate_optional_keys(&doc)?;
    Ok(vec![
        ("site/src/data/ref/config.json", pretty(&config_json(&doc))),
        ("site/src/data/ref/keybindings.json", pretty(&keybindings_json(&doc)?)),
    ])
}

fn pretty(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap();
    text.push('\n');
    text
}

fn blocks_json(blocks: &[Block]) -> Value {
    Value::Array(
        blocks
            .iter()
            .map(|b| match b {
                Block::Para(text) => json!({ "kind": "p", "text": text }),
                Block::Pre(text) => json!({ "kind": "pre", "text": text }),
            })
            .collect(),
    )
}

pub fn config_json(doc: &Doc) -> Value {
    let sections: Vec<Value> = doc
        .sections
        .iter()
        .filter(|s| !(s.name.is_empty() && s.keys.is_empty()))
        .map(|s| {
            let keys: Vec<Value> = s
                .keys
                .iter()
                .map(|k| {
                    json!({
                        "name": k.name,
                        "value": k.value,
                        "type": k.kind,
                        "optional": k.optional,
                        "summary": k.summary,
                        "description": blocks_json(&k.description),
                    })
                })
                .collect();
            let description = if s.name == "keybindings" {
                blocks_json(&s.description[..1.min(s.description.len())])
            } else {
                blocks_json(&s.description)
            };
            json!({
                "name": s.name,
                "commented": s.commented,
                "description": description,
                "keys": keys,
            })
        })
        .collect();
    json!({
        "source": "assets/spatil.toml",
        "intro": blocks_json(&doc.intro),
        "sections": sections,
    })
}

/// Every commented-out key, written in, must still be a valid config.
fn validate_optional_keys(doc: &Doc) -> Result<(), String> {
    for section in &doc.sections {
        for key in section.keys.iter().filter(|k| k.optional && !section.name.is_empty()) {
            let text = format!("[{}]\n{} = {}\n", section.name, key.name, key.value);
            toml::from_str::<SpatilConfig>(&text)
                .map_err(|err| format!("[{}] {} = {}: {err}", section.name, key.name, key.value))?;
        }
    }
    Ok(())
}

pub struct ActionDoc {
    pub names: Vec<String>,
    pub description: String,
}

/// The "Actions:" list in the comment above `[keybindings]`, and the prose around it.
pub fn actions(raw: &[String]) -> Result<(Vec<Block>, Vec<ActionDoc>, Vec<Block>), String> {
    let start = raw
        .iter()
        .position(|l| l.trim() == "Actions:")
        .ok_or("no \"Actions:\" line above [keybindings]")?;
    let syntax = config_doc::blocks(&raw[..start]);
    let mut list: Vec<ActionDoc> = Vec::new();
    let mut end = raw.len();
    for (i, line) in raw.iter().enumerate().skip(start + 1) {
        let trimmed = line.trim();
        let indent = line.len() - line.trim_start().len();
        if trimmed.starts_with('"') {
            let (names, description) = trimmed
                .split_once(" — ")
                .ok_or_else(|| format!("action line without \" — \": {trimmed}"))?;
            let names = names
                .split(" / ")
                .map(|n| n.trim().trim_matches('"').to_string())
                .collect();
            list.push(ActionDoc { names, description: description.trim().to_string() });
        } else if indent > 4 && !list.is_empty() {
            let last = list.last_mut().unwrap();
            last.description.push(' ');
            last.description.push_str(trimmed);
        } else {
            end = i;
            break;
        }
    }
    let notes: Vec<String> = raw[end..].iter().map(|l| l.trim_start().to_string()).collect();
    Ok((syntax, list, config_doc::blocks(&notes)))
}

/// `focus <left|right>` becomes `focus left` and `focus right`; `exec <command>` becomes `exec x`.
pub fn expand(name: &str) -> Vec<String> {
    let (Some(open), Some(close)) = (name.find('<'), name.find('>')) else {
        return vec![name.to_string()];
    };
    let inner = &name[open + 1..close];
    let options: Vec<&str> = if inner.contains('|') { inner.split('|').collect() } else { vec!["x"] };
    options
        .into_iter()
        .flat_map(|o| expand(&format!("{}{}{}", &name[..open], o, &name[close + 1..])))
        .collect()
}

pub fn keybindings_json(doc: &Doc) -> Result<Value, String> {
    let section = doc
        .sections
        .iter()
        .find(|s| s.name == "keybindings")
        .ok_or("no [keybindings] in assets/spatil.toml")?;
    let (syntax, list, notes) = actions(&section.raw)?;
    for action in &list {
        for name in action.names.iter().flat_map(|n| expand(n)) {
            if Action::parse(&name).is_none() {
                return Err(format!("the action list names {name:?}, which Action::parse rejects"));
            }
        }
    }
    let named: Vec<String> = list.iter().flat_map(|a| a.names.iter().flat_map(|n| expand(n))).collect();
    let free: Vec<&str> = list
        .iter()
        .flat_map(|a| &a.names)
        .filter(|n| n.contains('<') && !n.contains('|'))
        .map(|n| &n[..n.find('<').unwrap()])
        .collect();
    let builtin = SpatilConfig::default().keybindings;
    let mut bindings = Vec::new();
    for b in &section.bindings {
        if KeyCombo::parse(&b.combo).is_none() {
            return Err(format!("[keybindings] {:?}: not a key combo", b.combo));
        }
        if Action::parse(&b.action).is_none() {
            return Err(format!("[keybindings] {:?} = {:?}: not an action", b.combo, b.action));
        }
        if !named.contains(&b.action) && !free.iter().any(|p| b.action.starts_with(p)) {
            return Err(format!("[keybindings] {:?} = {:?}: the action list above it does not describe this action", b.combo, b.action));
        }
        bindings.push(json!({
            "combo": b.combo,
            "action": b.action,
            "note": b.note,
            "commented": b.commented,
            "builtin": builtin.get(&b.combo) == Some(&b.action),
            "lead": blocks_json(&b.lead),
        }));
    }
    let in_file: std::collections::HashSet<&str> =
        section.bindings.iter().filter(|b| !b.commented).map(|b| b.combo.as_str()).collect();
    let mut builtin_only: Vec<Value> = builtin
        .iter()
        .filter(|(combo, _)| !in_file.contains(combo.as_str()))
        .map(|(combo, action)| json!({ "combo": combo, "action": action }))
        .collect();
    builtin_only.sort_by(|a, b| a["combo"].as_str().cmp(&b["combo"].as_str()));
    let actions: Vec<Value> = list
        .iter()
        .map(|a| json!({ "names": a.names, "description": a.description }))
        .collect();
    Ok(json!({
        "source": "assets/spatil.toml",
        "syntax": blocks_json(&syntax),
        "actions": actions,
        "notes": blocks_json(&notes),
        "bindings": bindings,
        "builtin_only": builtin_only,
    }))
}

#[cfg(test)]
#[path = "tests/site_ref.rs"]
mod tests;
