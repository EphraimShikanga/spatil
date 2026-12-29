//! The apps on this computer: their desktop files read, and their commands taken apart without a shell.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::sanitize::sanitize_to;

/// No desktop file worth reading is larger, in bytes.
const LARGEST: u64 = 512 * 1024;
const LONGEST_NAME: usize = 120;
const LONGEST_COMMAND: usize = 4096;
const MOST_KEYWORDS: usize = 40;
/// How deep the folders are searched, and how many files are read at most.
const DEEPEST: usize = 8;
const MOST_FILES: usize = 4096;
/// What Spatil is called in `OnlyShowIn` and `NotShowIn`.
pub const DESKTOP: &str = "spatil";

/// The `[Desktop Entry]` group of a desktop file, in one language.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    /// `Type`: only "Application" can be opened.
    pub kind: String,
    pub name: Option<String>,
    /// What it is, such as "Web Browser".
    pub generic: Option<String>,
    pub keywords: Vec<String>,
    pub icon: Option<String>,
    pub exec: Option<String>,
    pub try_exec: Option<String>,
    pub folder: Option<PathBuf>,
    pub terminal: bool,
    pub wm_class: Option<String>,
    pub hidden: bool,
    pub no_display: bool,
    pub only_in: Option<Vec<String>>,
    pub not_in: Vec<String>,
}

/// An app you can open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct App {
    /// Its file's name without the end, such as "org.kde.dolphin".
    pub id: String,
    pub name: String,
    pub generic: Option<String>,
    pub keywords: Vec<String>,
    pub icon: Option<String>,
    /// The program and its arguments, ready to start.
    pub command: Vec<String>,
    pub folder: Option<PathBuf>,
    pub terminal: bool,
    pub wm_class: Option<String>,
}

impl App {
    /// Whether a window that calls itself `app_id` is this app's.
    pub fn is_called(&self, app_id: &str) -> bool {
        !app_id.is_empty()
            && (self.id.eq_ignore_ascii_case(app_id) || self.wm_class.as_deref().is_some_and(|class| class.eq_ignore_ascii_case(app_id)))
    }
}

/// The endings a localised key may have, the best first: `sr_YU@Latn` gives that, `sr_YU`,
/// `sr@Latn` and `sr`.
fn languages(locale: Option<&str>) -> Vec<String> {
    let Some(locale) = locale.filter(|l| !l.is_empty()) else { return Vec::new() };
    let (rest, modifier) = locale.split_once('@').map_or((locale, None), |(rest, m)| (rest, Some(m)));
    let base = rest.split('.').next().unwrap_or(rest);
    if matches!(base, "C" | "POSIX" | "") {
        return Vec::new();
    }
    let (language, country) = base.split_once('_').map_or((base, None), |(l, c)| (l, Some(c)));
    let mut out = Vec::new();
    if let (Some(country), Some(modifier)) = (country, modifier) {
        out.push(format!("{language}_{country}@{modifier}"));
    }
    out.extend(country.map(|country| format!("{language}_{country}")));
    out.extend(modifier.map(|modifier| format!("{language}@{modifier}")));
    out.push(language.to_string());
    out
}

/// A value with its `\s`, `\n`, `\t`, `\r` and `\\` read. Any other backslash stays: it may
/// belong to a list or to a command.
fn unescaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
    out
}

/// The parts of a list between its semicolons, where `\;` is one that isn't an end.
fn list(value: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            ';' => parts.push(String::new()),
            '\\' => match chars.next() {
                Some(';') => parts.last_mut().unwrap().push(';'),
                Some(other) => parts.last_mut().unwrap().extend(['\\', other]),
                None => {}
            },
            _ => parts.last_mut().unwrap().push(c),
        }
    }
    parts.iter().map(|part| unescaped(part).trim().to_string()).filter(|part| !part.is_empty()).collect()
}

/// Keeps the value in the best language seen so far.
struct Localised<T> {
    best: usize,
    value: Option<T>,
}

impl<T> Localised<T> {
    fn new() -> Self {
        Self { best: usize::MAX, value: None }
    }

    /// `rank` is 0 for the language wanted most; a value in none comes last.
    fn offer(&mut self, rank: usize, value: T) {
        if self.value.is_none() || rank < self.best {
            (self.best, self.value) = (rank, Some(value));
        }
    }
}

/// Reads one desktop file's text. What it doesn't say, or says wrongly, stays empty.
pub fn parse(text: &str, locale: Option<&str>) -> Entry {
    let languages = languages(locale);
    let mut entry = Entry::default();
    let (mut name, mut generic, mut keywords) = (Localised::new(), Localised::new(), Localised::new());
    let mut within = false;
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.starts_with('[') {
            within = line == "[Desktop Entry]";
            continue;
        }
        if !within || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        if value.is_empty() {
            continue;
        }
        let (key, language) = match key.strip_suffix(']').and_then(|key| key.split_once('[')) {
            Some((key, language)) => (key, Some(language)),
            None => (key, None),
        };
        let rank = match language {
            None => languages.len(),
            Some(language) => match languages.iter().position(|l| l == language) {
                Some(rank) => rank,
                None => continue,
            },
        };
        let words = || Some(sanitize_to(&unescaped(value), LONGEST_NAME)).filter(|words| !words.is_empty());
        let plain = || Some(unescaped(value));
        let yes = value == "true" || value == "1";
        match key {
            "Name" => words().into_iter().for_each(|v| name.offer(rank, v)),
            "GenericName" => words().into_iter().for_each(|v| generic.offer(rank, v)),
            "Keywords" => {
                let words = list(value).iter().take(MOST_KEYWORDS).map(|word| sanitize_to(word, LONGEST_NAME)).collect();
                keywords.offer(rank, words);
            }
            "Icon" if entry.icon.is_none() || language.is_none() => entry.icon = plain(),
            _ if language.is_some() => {}
            "Type" => entry.kind = value.to_string(),
            "Exec" => entry.exec = plain(),
            "TryExec" => entry.try_exec = plain(),
            "Path" => entry.folder = plain().map(PathBuf::from),
            "Terminal" => entry.terminal = yes,
            "StartupWMClass" => entry.wm_class = plain(),
            "Hidden" => entry.hidden = yes,
            "NoDisplay" => entry.no_display = yes,
            "OnlyShowIn" => entry.only_in = Some(list(value)),
            "NotShowIn" => entry.not_in = list(value),
            _ => {}
        }
    }
    (entry.name, entry.generic, entry.keywords) = (name.value, generic.value, keywords.value.unwrap_or_default());
    entry
}

/// One argument of a command: its letters, and which of them were written in quotes.
#[derive(Default)]
struct Argument {
    text: String,
    quoted: bool,
}

/// Splits a command as the Desktop Entry rules quote it. None if a quote never ends.
fn split(exec: &str) -> Option<Vec<Argument>> {
    let mut out = Vec::new();
    let mut now: Option<Argument> = None;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' | '\r' => out.extend(now.take()),
            '"' => {
                let argument = now.get_or_insert_default();
                argument.quoted = true;
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => argument.text.push(chars.next()?),
                        c => argument.text.push(c),
                    }
                }
            }
            c => now.get_or_insert_default().text.push(c),
        }
    }
    out.extend(now);
    Some(out)
}

/// The program and arguments of an `Exec` line, with its `%` codes filled in or, as there is no
/// file to open, left out. None if there is nothing to start.
pub fn command(exec: &str, name: &str, icon: Option<&str>, file: &Path) -> Option<Vec<String>> {
    if exec.len() > LONGEST_COMMAND || exec.contains('\0') {
        return None;
    }
    let mut out = Vec::new();
    for argument in split(exec)? {
        if argument.text == "%i" && !argument.quoted {
            out.extend(icon.into_iter().flat_map(|icon| ["--icon".to_string(), icon.to_string()]));
            continue;
        }
        let (mut text, mut codes) = (String::new(), false);
        let mut chars = argument.text.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                text.push(c);
                continue;
            }
            codes = true;
            match chars.next() {
                Some('%') => text.push('%'),
                Some('c') => text.push_str(name),
                Some('k') => text.push_str(&file.to_string_lossy()),
                _ => {}
            }
        }
        if !text.is_empty() || argument.quoted && !codes {
            out.push(text);
        }
    }
    (!out.first()?.is_empty()).then_some(out)
}

/// Terminals known to take a command, and what comes before it.
const TERMINALS: [(&str, &[&str]); 10] = [
    ("kitty", &[]),
    ("foot", &[]),
    ("ghostty", &["-e"]),
    ("alacritty", &["-e"]),
    ("wezterm", &["start", "--"]),
    ("konsole", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("ptyxis", &["--"]),
    ("kgx", &["--"]),
    ("xfce4-terminal", &["-x"]),
];

/// `command` as run in a terminal: by `xdg-terminal-exec`, else in the user's own (`$TERMINAL`),
/// else in the first there is. None if there is none.
pub fn in_terminal(command: &[String], own: Option<&str>, there: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let with = |program: &str, before: &[&str]| {
        let before = std::iter::once(program).chain(before.iter().copied()).map(str::to_string);
        Some(before.chain(command.iter().cloned()).collect())
    };
    if there("xdg-terminal-exec") {
        return with("xdg-terminal-exec", &[]);
    }
    if let Some(own) = own.map(str::trim).filter(|own| !own.is_empty() && there(own)) {
        let called = Path::new(own).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let before = TERMINALS.iter().find(|(name, _)| *name == called).map_or(&["-e"][..], |(_, before)| before);
        return with(own, before);
    }
    let (program, before) = TERMINALS.iter().find(|(name, _)| there(name))?;
    with(program, before)
}

/// Whether a program can be run: by its path, or from the folders in `PATH`.
pub fn on_path(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let runs = |path: &Path| path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    if program.contains('/') {
        return runs(Path::new(program));
    }
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| runs(&dir.join(program))))
}

/// The folders desktop files are in, the user's own first.
pub fn folders(data_home: Option<&Path>, data_dirs: &str) -> Vec<PathBuf> {
    let dirs = if data_dirs.split(':').all(str::is_empty) { "/usr/local/share:/usr/share" } else { data_dirs };
    let mut out: Vec<PathBuf> = Vec::new();
    for dir in data_home.map(Path::to_path_buf).into_iter().chain(dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from)) {
        let dir = dir.join("applications");
        if !out.contains(&dir) {
            out.push(dir);
        }
    }
    out
}

/// The folders of this session.
pub fn session_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")));
    folders(home.as_deref(), &std::env::var("XDG_DATA_DIRS").unwrap_or_default())
}

pub fn locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
}

/// Every desktop file under `folder`, with its id: a subfolder's name becomes the start of it.
fn files(folder: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut left = vec![(folder.to_path_buf(), String::new(), 0)];
    while let Some((dir, before, deep)) = left.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
            if let Some(id) = name.strip_suffix(".desktop") {
                if out.len() < MOST_FILES && !id.is_empty() {
                    out.push((format!("{before}{id}"), path));
                }
            } else if deep < DEEPEST && path.is_dir() {
                left.push((path.clone(), format!("{before}{name}-"), deep + 1));
            }
        }
    }
    out
}

fn text_of(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok().filter(|f| f.metadata().is_ok_and(|m| m.is_file()))?;
    let mut bytes = Vec::new();
    file.take(LARGEST + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LARGEST {
        tracing::warn!("{} is too large for a desktop file", path.display());
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The app a desktop file is, if it is one to show.
fn app(id: String, path: &Path, entry: Entry, there: &impl Fn(&str) -> bool) -> Option<App> {
    let here = |names: &[String]| names.iter().any(|name| name.eq_ignore_ascii_case(DESKTOP));
    let shown = entry.kind == "Application"
        && !entry.hidden
        && !entry.no_display
        && entry.only_in.as_deref().is_none_or(here)
        && !here(&entry.not_in)
        && entry.try_exec.as_deref().is_none_or(there);
    if !shown {
        return None;
    }
    let name = entry.name?;
    let Some(command) = command(&entry.exec?, &name, entry.icon.as_deref(), path) else {
        tracing::debug!("{} has no command that can be read", path.display());
        return None;
    };
    Some(App {
        id,
        name,
        generic: entry.generic,
        keywords: entry.keywords,
        icon: entry.icon,
        command,
        folder: entry.folder,
        terminal: entry.terminal,
        wm_class: entry.wm_class,
    })
}

/// Every app to show from `folders`, by name. The first file with an id counts, also when it
/// hides the app.
pub fn read(folders: &[PathBuf], locale: Option<&str>, there: impl Fn(&str) -> bool) -> Vec<App> {
    let mut known: HashSet<String> = HashSet::new();
    let mut out: Vec<App> = Vec::new();
    for (id, path) in folders.iter().flat_map(|folder| files(folder)) {
        if !known.insert(id.clone()) {
            continue;
        }
        let Some(text) = text_of(&path) else { continue };
        out.extend(app(id, &path, parse(&text, locale), &there));
    }
    out.sort_by_cached_key(|app| (app.name.to_lowercase(), app.id.clone()));
    out
}

/// The desktop file an app names itself by, in any of `folders`.
pub fn candidates(id: &str, folders: &[PathBuf]) -> Vec<PathBuf> {
    let id = id.trim_end_matches(".desktop");
    if id.is_empty() || id.contains('/') {
        return Vec::new();
    }
    folders.iter().map(|folder| folder.join(format!("{id}.desktop"))).collect()
}

/// What the desktop file of an app that calls itself `id` says, shown in the drawer or not.
pub fn find(id: &str, locale: Option<&str>) -> Option<Entry> {
    let folders = session_folders();
    let mut ids = vec![id.to_string()];
    if id.to_lowercase() != id {
        ids.push(id.to_lowercase());
    }
    let path = ids.iter().flat_map(|id| candidates(id, &folders)).find(|path| path.is_file())?;
    Some(parse(&text_of(&path)?, locale))
}

#[cfg(test)]
#[path = "tests/apps.rs"]
mod tests;
