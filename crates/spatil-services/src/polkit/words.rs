//! polkit's words: what an app wants, who may allow it, and what the helper says while it checks.

use std::collections::HashMap;
use std::ffi::CStr;

use zbus::zvariant::OwnedValue;

use crate::sanitize::{sanitize, sanitize_to};

const MOST_MESSAGE: usize = 1000;
const MOST_COMMAND: usize = 400;
/// More than anybody would choose from, and a limit on what one call can make us hold.
const MOST_PEOPLE: usize = 32;

/// Somebody who may allow it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub uid: u32,
    /// The name they log in with.
    pub user: String,
    /// The name people call them.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: u64,
    pub message: String,
    pub action: String,
    pub command: Option<String>,
    /// The program that needs it.
    pub pid: Option<u32>,
    /// Never empty. You come first, if you are one of them.
    pub people: Vec<Person>,
}

/// One line from the helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// It waits for one line of text.
    Asks(String),
    Error(String),
    Info(String),
    Right,
    Wrong,
}

impl Line {
    pub fn read(line: &str) -> Option<Self> {
        let words = |text: &str| sanitize(&unescape(text));
        if let Some(text) = line.strip_prefix("PAM_PROMPT_ECHO_OFF ").or_else(|| line.strip_prefix("PAM_PROMPT_ECHO_ON ")) {
            return Some(Self::Asks(words(text)));
        }
        if let Some(text) = line.strip_prefix("PAM_ERROR_MSG ") {
            return Some(Self::Error(words(text)));
        }
        if let Some(text) = line.strip_prefix("PAM_TEXT_INFO ") {
            return Some(Self::Info(words(text)));
        }
        match line.trim_end() {
            "SUCCESS" => Some(Self::Right),
            "FAILURE" => Some(Self::Wrong),
            _ => None,
        }
    }
}

/// Undoes GLib's `g_strescape`, which the helper writes its lines with.
fn unescape(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes().peekable();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        match bytes.next() {
            Some(b'b') => out.push(0x08),
            Some(b'f') => out.push(0x0c),
            Some(b'n') => out.push(b'\n'),
            Some(b'r') => out.push(b'\r'),
            Some(b't') => out.push(b'\t'),
            Some(b'v') => out.push(0x0b),
            Some(digit @ b'0'..=b'7') => {
                let mut value = u32::from(digit - b'0');
                for _ in 0..2 {
                    let Some(next) = bytes.next_if(|b| (b'0'..=b'7').contains(b)) else { break };
                    value = value * 8 + u32::from(next - b'0');
                }
                out.push(value as u8);
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What `BeginAuthentication` carries.
pub type Begin = (String, String, String, HashMap<String, String>, String, Vec<(String, HashMap<String, OwnedValue>)>);

/// The request to show, and the cookie polkit knows it by. None when nobody we know may allow it.
pub fn request(id: u64, begin: Begin, me: u32, person: impl Fn(u32) -> Option<Person>) -> Option<(Request, String)> {
    let (action, message, _icon, details, cookie, identities) = begin;
    let mut people: Vec<Person> = Vec::new();
    for (kind, about) in identities {
        // A group names nobody whose password could be asked for. polkit sends its members too.
        if kind != "unix-user" || people.len() == MOST_PEOPLE {
            continue;
        }
        let uid = about.get("uid").and_then(|value| value.downcast_ref::<u32>().ok());
        if let Some(found) = uid.and_then(&person).filter(|found| !people.contains(found)) {
            people.push(found);
        }
    }
    people.sort_by_key(|person| person.uid != me);
    if people.is_empty() {
        return None;
    }
    let detail = |name: &str| details.get(name).filter(|value| !value.trim().is_empty());
    let request = Request {
        id,
        message: sanitize_to(&message, MOST_MESSAGE),
        action: sanitize(&action),
        command: detail("command_line").or_else(|| detail("program")).map(|command| sanitize_to(command, MOST_COMMAND)),
        pid: detail("polkit.subject-pid").and_then(|pid| pid.parse().ok()).filter(|pid| *pid > 1),
        people,
    };
    Some((request, cookie))
}

/// A person from the system's list of users.
pub fn person(uid: u32) -> Option<Person> {
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut space = vec![0 as libc::c_char; 16 * 1024];
    let mut found = std::ptr::null_mut();
    // SAFETY: every pointer is to a local that outlives the call, and the length is the buffer's own.
    let failed = unsafe { libc::getpwuid_r(uid, &mut entry, space.as_mut_ptr(), space.len(), &mut found) };
    if failed != 0 || found.is_null() {
        return None;
    }
    // SAFETY: both point into `space`, and end with a zero.
    let text = |at: *const libc::c_char| (!at.is_null()).then(|| unsafe { CStr::from_ptr(at) }.to_string_lossy().into_owned());
    let user = text(entry.pw_name).filter(|user| !user.is_empty() && !user.contains('\n'))?;
    Some(Person { uid, name: called(&user, &text(entry.pw_gecos).unwrap_or_default()), user })
}

/// The first field of the "gecos" line is a person's full name, when they gave one.
fn called(user: &str, gecos: &str) -> String {
    let full = sanitize(gecos.split(',').next().unwrap_or_default());
    if full.is_empty() { sanitize(user) } else { full }
}

#[cfg(test)]
#[path = "../tests/polkit/words.rs"]
mod tests;
