//! Reads a commented TOML file into sections, keys and their prose.

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Para(String),
    Pre(String),
}

#[derive(Debug, Default)]
pub struct Key {
    pub name: String,
    pub value: String,
    pub kind: &'static str,
    /// Commented out in the file: unset unless the user writes it.
    pub optional: bool,
    pub summary: String,
    pub description: Vec<Block>,
}

#[derive(Debug, Default)]
pub struct Binding {
    pub combo: String,
    pub action: String,
    pub note: String,
    pub commented: bool,
    pub lead: Vec<Block>,
}

#[derive(Debug, Default)]
pub struct Section {
    /// Empty for the keys above the first header.
    pub name: String,
    pub commented: bool,
    /// `[[name]]`: an array of tables, one per entry.
    pub array: bool,
    pub description: Vec<Block>,
    pub raw: Vec<String>,
    pub keys: Vec<Key>,
    pub bindings: Vec<Binding>,
}

#[derive(Debug, Default)]
pub struct Doc {
    pub intro: Vec<Block>,
    pub sections: Vec<Section>,
}

pub fn parse(text: &str) -> Result<Doc, String> {
    let mut doc = Doc::default();
    doc.sections.push(Section::default());
    let mut pending: Vec<String> = Vec::new();
    // Keys that an indented comment line continues: usually the last key, or a run of keys
    // whose inline comments are one sentence.
    let mut cont: Vec<usize> = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        i += 1;

        if trimmed.is_empty() {
            if !pending.is_empty() {
                let blocks = blocks(&pending);
                if doc.sections.len() == 1 && doc.sections[0].keys.is_empty() && doc.intro.is_empty() {
                    doc.intro = blocks;
                } else {
                    let section = doc.sections.last_mut().unwrap();
                    section.raw.append(&mut pending);
                    section.description.extend(blocks);
                }
                pending.clear();
            }
            cont.clear();
            continue;
        }

        if let Some(text) = comment_text(line) {
            let section = doc.sections.last_mut().unwrap();
            if line.starts_with(char::is_whitespace) && !cont.is_empty() {
                for &k in &cont {
                    append(&mut section.keys[k].summary, text.trim());
                }
                continue;
            }
            cont.clear();
            if let Some((name, array)) = header(text.trim()) {
                let raw = std::mem::take(&mut pending);
                doc.sections.push(Section {
                    name,
                    array,
                    commented: true,
                    description: blocks(&raw),
                    raw,
                    ..Section::default()
                });
                continue;
            }
            if section.name == "keybindings" {
                if let Some((combo, action, note)) = binding(text.trim()) {
                    section.bindings.push(Binding {
                        combo,
                        action,
                        note,
                        commented: true,
                        lead: blocks(&std::mem::take(&mut pending)),
                    });
                    continue;
                }
            } else if let Some((name, value, kind, summary)) = key(text.trim()) {
                section.keys.push(Key {
                    name,
                    value,
                    kind,
                    optional: true,
                    summary,
                    description: blocks(&std::mem::take(&mut pending)),
                });
                cont = vec![section.keys.len() - 1];
                continue;
            }
            pending.push(text.to_string());
            continue;
        }

        if let Some((name, array)) = header(trimmed) {
            let raw = std::mem::take(&mut pending);
            doc.sections.push(Section {
                name,
                array,
                description: blocks(&raw),
                raw,
                ..Section::default()
            });
            cont.clear();
            continue;
        }

        let mut entry = trimmed.to_string();
        while !balanced(&entry) && i < lines.len() {
            entry.push('\n');
            entry.push_str(lines[i]);
            i += 1;
        }
        let section = doc.sections.last_mut().unwrap();
        if section.name == "keybindings" {
            let (combo, action, note) =
                binding(&entry).ok_or_else(|| format!("line {i}: not a binding: {entry}"))?;
            section.bindings.push(Binding {
                combo,
                action,
                note,
                commented: false,
                lead: blocks(&std::mem::take(&mut pending)),
            });
            cont.clear();
            continue;
        }
        let (name, value, kind, summary) =
            key(&entry).ok_or_else(|| format!("line {i}: not a key: {entry}"))?;
        let description = blocks(&std::mem::take(&mut pending));
        let raw_comment = split_inline(entry.lines().next().unwrap_or("")).1.unwrap_or_default();
        let joins_previous = raw_comment.starts_with("  ") && !cont.is_empty();
        let index = section.keys.len();
        let summary = if joins_previous {
            let first = cont[0];
            for &k in &cont {
                append(&mut section.keys[k].summary, &summary);
            }
            section.keys[first].summary.clone()
        } else {
            summary
        };
        section.keys.push(Key {
            name,
            value,
            kind,
            optional: false,
            summary,
            description,
        });
        if joins_previous {
            cont.push(index);
        } else {
            cont = vec![index];
        }
    }
    if !pending.is_empty() {
        let section = doc.sections.last_mut().unwrap();
        section.description.extend(blocks(&pending));
        section.raw.append(&mut pending);
    }
    Ok(doc)
}

/// The text of a comment line, without the `#` and the one space after it.
pub fn comment_text(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('#')?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

/// `[name]`, or `[[name]]` (true).
fn header(text: &str) -> Option<(String, bool)> {
    let name = text.strip_prefix('[')?.strip_suffix(']')?;
    let (name, array) = match name.strip_prefix('[').and_then(|n| n.strip_suffix(']')) {
        Some(inner) => (inner, true),
        None => (name, false),
    };
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.'))
        .then(|| (name.to_string(), array))
}

/// `name = value  # comment`, when `name = value` is valid TOML.
fn key(entry: &str) -> Option<(String, String, &'static str, String)> {
    let (first, rest) = entry.split_once('\n').map_or((entry, ""), |(a, b)| (a, b));
    let (code, comment) = split_inline(first);
    let (name, value) = code.split_once('=')?;
    let name = name.trim();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let value = if rest.is_empty() {
        value.trim().to_string()
    } else {
        format!("{}\n{}", value.trim(), rest)
    };
    let table: toml::Table = toml::from_str(&format!("{name} = {value}")).ok()?;
    let kind = match table.get(name)? {
        toml::Value::Boolean(_) => "bool",
        toml::Value::Integer(_) => "integer",
        toml::Value::Float(_) => "float",
        toml::Value::String(_) => "string",
        toml::Value::Array(_) => "array",
        toml::Value::Table(_) => "table",
        toml::Value::Datetime(_) => "datetime",
    };
    Some((name.to_string(), value, kind, comment.unwrap_or_default().trim().to_string()))
}

fn binding(entry: &str) -> Option<(String, String, String)> {
    let (code, comment) = split_inline(entry);
    let table: toml::Table = toml::from_str(code).ok()?;
    let (combo, action) = table.into_iter().next()?;
    Some((combo, action.as_str()?.to_string(), comment.unwrap_or_default().trim().to_string()))
}

/// Splits `code  # comment` at the first `#` outside a string.
pub fn split_inline(line: &str) -> (&str, Option<String>) {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (at, c) in line.char_indices() {
        match quote {
            Some(q) => {
                if escaped {
                    escaped = false;
                } else if c == '\\' && q == '"' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' => {
                let text = &line[at + 1..];
                let text = text.strip_prefix(' ').unwrap_or(text);
                return (line[..at].trim_end(), Some(text.to_string()));
            }
            None => {}
        }
    }
    (line.trim_end(), None)
}

fn balanced(entry: &str) -> bool {
    let mut depth = 0i32;
    for line in entry.lines() {
        let (code, _) = split_inline(line);
        let mut quote: Option<char> = None;
        for c in code.chars() {
            match quote {
                Some(q) if c == q => quote = None,
                Some(_) => {}
                None if c == '"' || c == '\'' => quote = Some(c),
                None if c == '[' => depth += 1,
                None if c == ']' => depth -= 1,
                None => {}
            }
        }
    }
    depth <= 0 || !entry.trim_start().contains('=')
}

fn append(to: &mut String, text: &str) {
    if text.is_empty() {
        return;
    }
    if !to.is_empty() {
        to.push(' ');
    }
    to.push_str(text);
}

/// Comment lines into paragraphs and preformatted runs (lines indented two or more).
pub fn blocks(lines: &[String]) -> Vec<Block> {
    let mut out = Vec::new();
    let mut para = String::new();
    let mut pre: Vec<&str> = Vec::new();
    let flush_pre = |pre: &mut Vec<&str>, out: &mut Vec<Block>| {
        if pre.is_empty() {
            return;
        }
        let indent = pre
            .iter()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.len() - l.trim_start().len())
            .min()
            .unwrap_or(0);
        let text: Vec<&str> = pre.iter().map(|l| l.get(indent..).unwrap_or("").trim_end()).collect();
        out.push(Block::Pre(text.join("\n")));
        pre.clear();
    };
    for line in lines {
        if line.trim().is_empty() {
            if !para.is_empty() {
                out.push(Block::Para(std::mem::take(&mut para)));
            }
            flush_pre(&mut pre, &mut out);
        } else if line.starts_with("  ") {
            if !para.is_empty() {
                out.push(Block::Para(std::mem::take(&mut para)));
            }
            pre.push(line);
        } else {
            flush_pre(&mut pre, &mut out);
            append(&mut para, line.trim());
        }
    }
    if !para.is_empty() {
        out.push(Block::Para(para));
    }
    flush_pre(&mut pre, &mut out);
    out
}

#[cfg(test)]
#[path = "tests/config_doc.rs"]
mod tests;
