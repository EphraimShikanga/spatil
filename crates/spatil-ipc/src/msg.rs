//! `spatil msg`: a command line, as words, turned into the socket's `SpatilCommand`.

use crate::SpatilCommand;

/// The commands whose first whole number is the window they act on.
pub const WINDOW_COMMANDS: &[&str] = &[
    "land",
    "move",
    "move_cluster",
    "place",
    "place_alone",
    "show",
    "map",
    "close",
];

/// What an old command is called now.
pub fn renamed(command: &str) -> Option<&'static str> {
    match command {
        "village" => Some("; it is now called \"workspace\""),
        "rename_village" => Some("; it is now called \"rename_workspace\""),
        "restore" | "restore_window" => Some("; \"land\" brings a window to you"),
        _ => None,
    }
}

/// Splits a line into words as a shell would for these: spaces separate, quotes group, and a
/// backslash in double quotes escapes the next character.
pub fn split(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => words.extend(word.take()),
            '\'' => {
                let w = word.get_or_insert_with(String::new);
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => w.push(c),
                        None => return Err("a ' quote is never closed".into()),
                    }
                }
            }
            '"' => {
                let w = word.get_or_insert_with(String::new);
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => w.extend(chars.next()),
                        Some(c) => w.push(c),
                        None => return Err("a \" quote is never closed".into()),
                    }
                }
            }
            c => word.get_or_insert_with(String::new).push(c),
        }
    }
    words.extend(word);
    Ok(words)
}

/// `[spatil msg] <command> [window] [numbers…] [words…]`, with `-w N` for the window and
/// `--line TEXT` for each of `lines`. Numbers go to `args` and the other words, joined, to `text`.
pub fn parse(words: &[String]) -> Result<SpatilCommand, String> {
    let mut words = words.iter().map(String::as_str).peekable();
    if words.peek() == Some(&"spatil") {
        words.next();
        if words.next() != Some("msg") {
            return Err("only `spatil msg …` talks to the socket".into());
        }
    }
    let Some(name) = words.next() else {
        return Err("no command".into());
    };
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(format!("{name:?} is not a command name"));
    }
    if let Some(now) = renamed(name) {
        return Err(format!("there is no command {name:?}{now}"));
    }
    let mut cmd = SpatilCommand::new(name);
    let takes_window = WINDOW_COMMANDS.contains(&name);
    let mut text = Vec::new();
    while let Some(word) = words.next() {
        match word {
            "-w" | "--window" => {
                let id = words.next().ok_or("-w needs a window id")?;
                cmd.window_id = Some(
                    id.parse()
                        .map_err(|_| format!("{id:?} is not a window id"))?,
                );
            }
            "--line" => cmd
                .lines
                .push(words.next().ok_or("--line needs some text")?.to_string()),
            _ if takes_window
                && cmd.window_id.is_none()
                && text.is_empty()
                && word.parse::<u32>().is_ok() =>
            {
                cmd.window_id = word.parse().ok();
            }
            _ => match word.parse::<f32>() {
                Ok(n) if n.is_finite() => cmd.args.push(n),
                _ => text.push(word),
            },
        }
    }
    if !text.is_empty() {
        cmd.text = Some(text.join(" "));
    }
    Ok(cmd)
}

/// `split`, then `parse`.
pub fn parse_line(line: &str) -> Result<SpatilCommand, String> {
    parse(&split(line)?)
}

/// Sends a `spatil msg` line to the compositor listening as `socket_name`, and for a command
/// that answers, waits up to `wait` for its event.
#[cfg(unix)]
pub fn send(
    socket_name: &str,
    words: &[String],
    wait: std::time::Duration,
) -> Result<Option<crate::SpatilEvent>, String> {
    send_to(&crate::socket_path(socket_name), words, wait)
}

/// `send`, to the socket at `path`.
#[cfg(unix)]
pub fn send_to(
    path: &std::path::Path,
    words: &[String],
    wait: std::time::Duration,
) -> Result<Option<crate::SpatilEvent>, String> {
    let cmd = parse(words)?;
    let doc = crate::catalogue::command(&cmd.command)
        .ok_or_else(|| format!("{:?} is not a command Spatil knows", cmd.command))?;
    let stream = std::os::unix::net::UnixStream::connect(path)
        .map_err(|e| format!("{}: {e}; is Spatil running?", path.display()))?;
    let mut client = crate::Client::from_stream(stream);
    client.send(&cmd).map_err(|e| e.to_string())?;
    let Some(reply) = doc.reply else {
        return Ok(None);
    };
    client.set_timeout(Some(wait)).map_err(|e| e.to_string())?;
    // Every connected script hears every event, so skip the ones that aren't the answer.
    loop {
        match client.next_event() {
            Ok(Some(event)) if event.event == reply => return Ok(Some(event)),
            Ok(Some(_)) => {}
            Ok(None) => return Err("Spatil closed the socket".into()),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Err(format!("no {reply} event within {} ms", wait.as_millis()));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

#[cfg(test)]
#[path = "tests/msg.rs"]
mod tests;
