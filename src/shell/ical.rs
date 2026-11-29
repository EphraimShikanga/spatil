//! iCalendar (RFC 5545), shared by every provider: parsing, TZif/POSIX/VTIMEZONE zones and recurrence expansion.

use std::collections::HashMap;
use std::path::PathBuf;

/// (year, month 1-12, day)
pub type Date = (i32, u32, u32);
pub const DAY: i64 = 86_400;
const MAX_PERIODS: i64 = 100_000;
const WEEKDAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

// ---- Civil time (wall seconds: seconds since 1970-01-01 00:00 of the wall clock) ----

pub fn days_from_civil((y, m, d): Date) -> i64 {
    let y = if m <= 2 { y as i64 - 1 } else { y as i64 };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn civil_from_days(z: i64) -> Date {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((yoe + era * 400 + i64::from(m <= 2)) as i32, m, d)
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// 0 = Monday … 6 = Sunday.
pub fn weekday(days: i64) -> u32 {
    (days + 3).rem_euclid(7) as u32
}

pub fn wall(date: Date, secs: i64) -> i64 {
    days_from_civil(date) * DAY + secs
}

pub fn date_of(wall: i64) -> Date {
    civil_from_days(wall.div_euclid(DAY))
}

/// "HH:MM"
pub fn hm(wall: i64) -> String {
    let s = wall.rem_euclid(DAY);
    format!("{:02}:{:02}", s / 3600, s % 3600 / 60)
}

fn digits(s: &str) -> Option<i64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

fn parse_date(s: &str) -> Option<Date> {
    if s.len() != 8 || !s.is_ascii() {
        return None;
    }
    let (y, m, d) = (digits(&s[0..4])? as i32, digits(&s[4..6])? as u32, digits(&s[6..8])? as u32);
    ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)).then_some((y, m, d))
}

/// `YYYYMMDDTHHMMSS[Z]` as wall seconds, and whether it is UTC.
fn parse_datetime(s: &str) -> Option<(i64, bool)> {
    let (s, utc) = match s.strip_suffix(['Z', 'z']) {
        Some(rest) => (rest, true),
        None => (s, false),
    };
    if s.len() != 15 || !s.is_ascii() || !matches!(s.as_bytes()[8], b'T' | b't') {
        return None;
    }
    let date = parse_date(&s[..8])?;
    let (h, mi, se) = (digits(&s[9..11])?, digits(&s[11..13])?, digits(&s[13..15])?);
    (h < 24 && mi < 60 && se <= 60).then(|| (wall(date, h * 3600 + mi * 60 + se.min(59)), utc))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Time {
    Date(Date),
    Floating(i64),
    Utc(i64),
    /// Wall seconds in the named zone.
    Zoned(i64, String),
}

impl Time {
    pub fn parse(value: &str, tzid: Option<&str>, is_date: bool) -> Option<Time> {
        let v = value.trim();
        if is_date || v.len() == 8 {
            return parse_date(v).map(Time::Date);
        }
        let (w, utc) = parse_datetime(v)?;
        Some(match (utc, tzid) {
            (true, _) => Time::Utc(w),
            (false, Some(id)) => Time::Zoned(w, id.to_string()),
            (false, None) => Time::Floating(w),
        })
    }

    /// Every value of a DTSTART/EXDATE/RDATE-like property (a PERIOD contributes its start).
    pub fn of(p: &Property) -> Vec<Time> {
        let tzid = p.param("TZID");
        let is_date = p.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE"));
        p.value.split(',').filter_map(|v| Time::parse(v.split('/').next().unwrap_or(v), tzid, is_date)).collect()
    }

    fn tzid(&self) -> Option<&str> {
        match self {
            Time::Zoned(_, id) => Some(id),
            _ => None,
        }
    }
}

/// A DURATION: weeks and days are nominal (wall-clock days), the time part exact seconds (RFC 5545 §3.3.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Duration {
    pub days: i64,
    pub secs: i64,
}

pub fn parse_duration(s: &str) -> Option<Duration> {
    let s = s.trim();
    let (neg, s) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let s = s.strip_prefix(['P', 'p'])?;
    let (mut days, mut secs, mut num, mut time, mut any) = (0i64, 0i64, String::new(), false, false);
    for c in s.chars() {
        match c.to_ascii_uppercase() {
            '0'..='9' => num.push(c),
            'T' => time = true,
            unit @ ('W' | 'D' | 'H' | 'M' | 'S') => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                any = true;
                match (unit, time) {
                    ('W', _) => days += 7 * n,
                    ('D', _) => days += n,
                    ('H', true) => secs += 3600 * n,
                    ('M', true) => secs += 60 * n,
                    ('S', true) => secs += n,
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    let sign = if neg { -1 } else { 1 };
    (any && num.is_empty()).then_some(Duration { days: sign * days, secs: sign * secs })
}

/// `+0100`, `-0500`, `+053000` in seconds east of UTC.
fn parse_utc_offset(s: &str) -> Option<i32> {
    let s = s.trim();
    let sign = match s.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let d = &s[1..];
    if !(d.len() == 4 || d.len() == 6) || !d.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let part = |r: std::ops::Range<usize>| d.get(r).and_then(|p| p.parse::<i32>().ok()).unwrap_or(0);
    Some(sign * (part(0..2) * 3600 + part(2..4) * 60 + part(4..6)))
}

pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

// ---- Content lines and components ----

#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    pub name: String,
    pub params: Vec<(String, String)>,
    pub value: String,
}

impl Property {
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Component {
    pub name: String,
    pub props: Vec<Property>,
    pub children: Vec<Component>,
}

impl Component {
    pub fn prop(&self, name: &str) -> Option<&Property> {
        self.props.iter().find(|p| p.name == name)
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Property> {
        self.props.iter().filter(move |p| p.name == name)
    }
}

/// Splits into content lines, joining folded continuations (CRLF or LF, then one space or tab).
pub fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        match (line.as_bytes().first(), out.last_mut()) {
            (Some(b' ' | b'\t'), Some(last)) => last.push_str(&line[1..]),
            _ => out.push(line.to_string()),
        }
    }
    out.retain(|l| !l.trim().is_empty());
    out
}

pub fn parse_line(line: &str) -> Option<Property> {
    let end = line.find([';', ':'])?;
    let name = line[..end].trim().to_ascii_uppercase();
    if name.is_empty() {
        return None;
    }
    let mut params = Vec::new();
    let mut rest = &line[end..];
    loop {
        if let Some(value) = rest.strip_prefix(':') {
            return Some(Property { name, params, value: value.to_string() });
        }
        rest = rest.strip_prefix(';')?;
        let eq = rest.find('=')?;
        if rest[..eq].contains(':') {
            return None;
        }
        let pname = rest[..eq].trim().to_ascii_uppercase();
        rest = &rest[eq + 1..];
        let mut values = Vec::new();
        loop {
            if let Some(quoted) = rest.strip_prefix('"') {
                let close = quoted.find('"')?;
                values.push(quoted[..close].to_string());
                rest = &quoted[close + 1..];
            } else {
                let stop = rest.find([',', ';', ':'])?;
                values.push(rest[..stop].to_string());
                rest = &rest[stop..];
            }
            match rest.strip_prefix(',') {
                Some(r) => rest = r,
                None => break,
            }
        }
        params.push((pname, values.join(",")));
    }
}

/// The top-level components of `text`; unterminated ones are dropped.
pub fn parse(text: &str) -> Vec<Component> {
    let mut stack: Vec<Component> = Vec::new();
    let mut out = Vec::new();
    for line in unfold(text) {
        let Some(p) = parse_line(&line) else { continue };
        match p.name.as_str() {
            "BEGIN" => stack.push(Component { name: p.value.trim().to_ascii_uppercase(), ..Component::default() }),
            "END" => {
                if let Some(c) = stack.pop() {
                    match stack.last_mut() {
                        Some(parent) => parent.children.push(c),
                        None => out.push(c),
                    }
                }
            }
            _ => {
                if let Some(c) = stack.last_mut() {
                    c.props.push(p);
                }
            }
        }
    }
    out
}

// ---- Recurrence rules ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freq {
    Secondly,
    Minutely,
    Hourly,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RRule {
    pub freq: Freq,
    pub interval: u32,
    pub count: Option<u32>,
    pub until: Option<Time>,
    /// (ordinal, weekday 0 = Monday); ordinal 0 is every such weekday in the period.
    pub by_day: Vec<(i32, u32)>,
    pub by_month_day: Vec<i32>,
    pub by_month: Vec<u32>,
    pub by_set_pos: Vec<i32>,
    pub wkst: u32,
    /// Parts not expanded here (BYWEEKNO, BYYEARDAY, BYHOUR, BYMINUTE, BYSECOND); with any, only DTSTART is produced.
    pub unsupported: Vec<String>,
}

fn parse_weekday(s: &str) -> Option<u32> {
    WEEKDAYS.iter().position(|w| w.eq_ignore_ascii_case(s.trim())).map(|i| i as u32)
}

impl RRule {
    pub fn parse(value: &str) -> Option<RRule> {
        let mut freq = None;
        let mut r = RRule {
            freq: Freq::Daily,
            interval: 1,
            count: None,
            until: None,
            by_day: Vec::new(),
            by_month_day: Vec::new(),
            by_month: Vec::new(),
            by_set_pos: Vec::new(),
            wkst: 0,
            unsupported: Vec::new(),
        };
        for part in value.trim().split(';') {
            let Some((k, v)) = part.split_once('=') else { continue };
            let v = v.trim();
            let ints = || v.split(',').map(|x| x.trim().parse::<i32>().ok()).collect::<Option<Vec<_>>>();
            match k.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    freq = Some(match v.to_ascii_uppercase().as_str() {
                        "SECONDLY" => Freq::Secondly,
                        "MINUTELY" => Freq::Minutely,
                        "HOURLY" => Freq::Hourly,
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        _ => return None,
                    })
                }
                "INTERVAL" => r.interval = v.parse().ok().filter(|n| *n > 0)?,
                "COUNT" => r.count = Some(v.parse().ok()?),
                "UNTIL" => r.until = Some(Time::parse(v, None, false)?),
                "BYDAY" => {
                    for d in v.split(',') {
                        let d = d.trim();
                        if d.len() < 2 || !d.is_ascii() {
                            return None;
                        }
                        let (ord, wd) = d.split_at(d.len() - 2);
                        let ord = if ord.is_empty() { 0 } else { ord.parse().ok()? };
                        r.by_day.push((ord, parse_weekday(wd)?));
                    }
                }
                "BYMONTHDAY" => r.by_month_day = ints()?.into_iter().filter(|d| (1..=31).contains(&d.abs())).collect(),
                "BYMONTH" => r.by_month = ints()?.into_iter().filter(|m| (1..=12).contains(m)).map(|m| m as u32).collect(),
                "BYSETPOS" => r.by_set_pos = ints()?.into_iter().filter(|p| *p != 0).collect(),
                "WKST" => r.wkst = parse_weekday(v)?,
                part @ ("BYWEEKNO" | "BYYEARDAY" | "BYHOUR" | "BYMINUTE" | "BYSECOND") => r.unsupported.push(part.to_string()),
                _ => {}
            }
        }
        r.freq = freq?;
        Some(r)
    }

    pub fn supported(&self) -> bool {
        self.unsupported.is_empty()
    }
}

fn day_matches(rule: &RRule, d: i64) -> bool {
    let (y, m, md) = civil_from_days(d);
    let n = days_in_month(y, m) as i32;
    (rule.by_month.is_empty() || rule.by_month.contains(&m))
        && (rule.by_month_day.is_empty() || rule.by_month_day.iter().any(|&v| v == md as i32 || (v < 0 && n + 1 + v == md as i32)))
        && (rule.by_day.is_empty() || rule.by_day.iter().any(|(_, wd)| *wd == weekday(d)))
}

fn nth_weekdays(first: i64, len: i64, by_day: &[(i32, u32)]) -> Vec<i64> {
    let mut out = Vec::new();
    for &(ord, wd) in by_day {
        let first_match = first + ((wd + 7 - weekday(first)) % 7) as i64;
        let all: Vec<i64> = (0..).map(|i| first_match + 7 * i).take_while(|d| *d < first + len).collect();
        match ord {
            0 => out.extend(all),
            o if o > 0 => out.extend(all.get(o as usize - 1)),
            o => out.extend(all.len().checked_sub(o.unsigned_abs() as usize).and_then(|i| all.get(i))),
        }
    }
    out
}

fn month_days(rule: &RRule, y: i32, m: u32, sd: u32) -> Vec<i64> {
    let first = days_from_civil((y, m, 1));
    let n = days_in_month(y, m) as i64;
    let by_md: Vec<i64> = rule
        .by_month_day
        .iter()
        .filter_map(|&v| {
            let d = if v > 0 { v as i64 } else { n + 1 + v as i64 };
            (1..=n).contains(&d).then_some(first + d - 1)
        })
        .collect();
    match (by_md.is_empty(), rule.by_day.is_empty()) {
        (false, false) => by_md.into_iter().filter(|d| rule.by_day.iter().any(|(_, wd)| *wd == weekday(*d))).collect(),
        (false, true) => by_md,
        (true, false) => nth_weekdays(first, n, &rule.by_day),
        (true, true) if (sd as i64) <= n => vec![first + sd as i64 - 1],
        (true, true) => Vec::new(),
    }
}

fn year_days(rule: &RRule, y: i32, sm: u32, sd: u32) -> Vec<i64> {
    if !rule.by_month.is_empty() {
        return rule.by_month.iter().flat_map(|&m| month_days(rule, y, m, sd)).collect();
    }
    if !rule.by_month_day.is_empty() {
        return (1..=12).flat_map(|m| month_days(rule, y, m, sd)).collect();
    }
    if !rule.by_day.is_empty() {
        let first = days_from_civil((y, 1, 1));
        return nth_weekdays(first, days_from_civil((y + 1, 1, 1)) - first, &rule.by_day);
    }
    if sd <= days_in_month(y, sm) { vec![days_from_civil((y, sm, sd))] } else { Vec::new() }
}

fn set_pos(days: &[i64], pos: &[i32]) -> Vec<i64> {
    let n = days.len() as i32;
    pos.iter()
        .filter_map(|&p| {
            let i = if p > 0 { p - 1 } else { n + p };
            (0..n).contains(&i).then(|| days[i as usize])
        })
        .collect()
}

/// Occurrence starts (wall seconds) of `rule` from `start`, within `[from, to]`, and not after
/// `until`. DTSTART is always the first occurrence and counts toward COUNT.
pub fn rrule_starts(rule: &RRule, start: i64, until: Option<i64>, from: i64, to: i64) -> Vec<i64> {
    let mut out = Vec::new();
    let past = |t: i64| t > to || until.is_some_and(|u| t > u);
    if start <= to && start >= from {
        out.push(start);
    }
    let mut count = 1u32;
    if rule.count.is_some_and(|c| c <= 1) || !rule.supported() || start > to {
        return out;
    }
    let interval = rule.interval.max(1) as i64;
    let sday = start.div_euclid(DAY);
    let tod = start.rem_euclid(DAY);
    let (sy, sm, sd) = civil_from_days(sday);
    let unit = match rule.freq {
        Freq::Secondly => Some(1),
        Freq::Minutely => Some(60),
        Freq::Hourly => Some(3600),
        Freq::Daily => Some(DAY),
        Freq::Weekly => Some(7 * DAY),
        Freq::Monthly | Freq::Yearly => None,
    };
    // Without COUNT nothing before `from` matters, so jump close to it.
    let k0 = if rule.count.is_none() && from > start {
        let (fy, fm, _) = date_of(from);
        let periods = match unit {
            Some(u) => (from - start) / (u * interval),
            None if rule.freq == Freq::Monthly => ((fy as i64 * 12 + fm as i64) - (sy as i64 * 12 + sm as i64)) / interval,
            None => (fy - sy) as i64 / interval,
        };
        (periods - 1).max(0)
    } else {
        0
    };
    for k in k0..k0 + MAX_PERIODS {
        let (period_start, mut days) = match rule.freq {
            Freq::Secondly | Freq::Minutely | Freq::Hourly => {
                let t = start + k * interval * unit.unwrap_or(1);
                if k == 0 {
                    continue;
                }
                if past(t) {
                    break;
                }
                if !day_matches(rule, t.div_euclid(DAY)) {
                    continue;
                }
                count += 1;
                if t >= from {
                    out.push(t);
                }
                if rule.count.is_some_and(|c| count >= c) {
                    break;
                }
                continue;
            }
            Freq::Daily => {
                let d = sday + k * interval;
                (d * DAY, if day_matches(rule, d) { vec![d] } else { Vec::new() })
            }
            Freq::Weekly => {
                let shift = |wd: u32| ((wd + 7 - rule.wkst) % 7) as i64;
                let week = sday - shift(weekday(sday)) + k * 7 * interval;
                let mut days: Vec<i64> = if rule.by_day.is_empty() {
                    vec![week + shift(weekday(sday))]
                } else {
                    rule.by_day.iter().map(|(_, wd)| week + shift(*wd)).collect()
                };
                days.retain(|d| rule.by_month.is_empty() || rule.by_month.contains(&civil_from_days(*d).1));
                (week * DAY, days)
            }
            Freq::Monthly => {
                let mi = sy as i64 * 12 + sm as i64 - 1 + k * interval;
                let (y, m) = (mi.div_euclid(12) as i32, (mi.rem_euclid(12) + 1) as u32);
                let days = if rule.by_month.is_empty() || rule.by_month.contains(&m) { month_days(rule, y, m, sd) } else { Vec::new() };
                (days_from_civil((y, m, 1)) * DAY, days)
            }
            Freq::Yearly => {
                let y = sy + (k * interval) as i32;
                (days_from_civil((y, 1, 1)) * DAY, year_days(rule, y, sm, sd))
            }
        };
        if past(period_start) {
            break;
        }
        days.sort_unstable();
        days.dedup();
        if !rule.by_set_pos.is_empty() {
            days = set_pos(&days, &rule.by_set_pos);
            days.sort_unstable();
            days.dedup();
        }
        for d in days {
            let t = d * DAY + tod;
            if t <= start {
                continue;
            }
            if past(t) {
                return out;
            }
            count += 1;
            if t >= from {
                out.push(t);
            }
            if rule.count.is_some_and(|c| count >= c) {
                return out;
            }
        }
    }
    out
}

// ---- Time zones ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuleDay {
    /// Jn: 1-365, February 29 never counted.
    Julian1(u32),
    /// n: 0-365, leap days counted.
    Julian0(u32),
    /// Mm.w.d: month, week 1-5 (5 = last), weekday 0 = Sunday.
    Mwd(u32, u32, u32),
}

/// A POSIX TZ string (the TZif footer): standard offset, and an optional DST offset with its rules.
#[derive(Debug, Clone, PartialEq)]
struct Posix {
    std: i32,
    dst: Option<(i32, RuleDay, i32, RuleDay, i32)>,
}

fn posix_name(b: &[u8], i: &mut usize) -> Option<()> {
    if b.get(*i) == Some(&b'<') {
        *i += b[*i..].iter().position(|c| *c == b'>')? + 1;
    } else {
        let start = *i;
        while *i < b.len() && b[*i].is_ascii_alphabetic() {
            *i += 1;
        }
        if *i - start < 3 {
            return None;
        }
    }
    Some(())
}

fn posix_num(b: &[u8], i: &mut usize) -> Option<i32> {
    let start = *i;
    while *i < b.len() && b[*i].is_ascii_digit() {
        *i += 1;
    }
    std::str::from_utf8(&b[start..*i]).ok()?.parse().ok()
}

/// `[+-]hh[:mm[:ss]]` in seconds.
fn posix_hms(b: &[u8], i: &mut usize) -> Option<i32> {
    let sign = match b.get(*i) {
        Some(b'-') => {
            *i += 1;
            -1
        }
        Some(b'+') => {
            *i += 1;
            1
        }
        _ => 1,
    };
    let mut parts = [0i32; 3];
    for (k, part) in parts.iter_mut().enumerate() {
        *part = posix_num(b, i)?;
        if k < 2 && b.get(*i) == Some(&b':') {
            *i += 1;
        } else {
            break;
        }
    }
    Some(sign * (parts[0] * 3600 + parts[1] * 60 + parts[2]))
}

fn posix_rule(b: &[u8], i: &mut usize) -> Option<(RuleDay, i32)> {
    let day = match b.get(*i)? {
        b'M' => {
            *i += 1;
            let m = posix_num(b, i)? as u32;
            (b.get(*i) == Some(&b'.')).then_some(())?;
            *i += 1;
            let w = posix_num(b, i)? as u32;
            (b.get(*i) == Some(&b'.')).then_some(())?;
            *i += 1;
            let d = posix_num(b, i)? as u32;
            ((1..=12).contains(&m) && (1..=5).contains(&w) && d <= 6).then_some(RuleDay::Mwd(m, w, d))?
        }
        b'J' => {
            *i += 1;
            RuleDay::Julian1(posix_num(b, i)?.clamp(1, 365) as u32)
        }
        _ => RuleDay::Julian0(posix_num(b, i)?.clamp(0, 365) as u32),
    };
    let time = if b.get(*i) == Some(&b'/') {
        *i += 1;
        posix_hms(b, i)?
    } else {
        7200
    };
    Some((day, time))
}

fn parse_posix(s: &str) -> Option<Posix> {
    let b = s.trim().as_bytes();
    let mut i = 0;
    posix_name(b, &mut i)?;
    let std = -posix_hms(b, &mut i)?;
    if i == b.len() {
        return Some(Posix { std, dst: None });
    }
    posix_name(b, &mut i)?;
    let dst = if i < b.len() && b[i] != b',' { -posix_hms(b, &mut i)? } else { std + 3600 };
    let (start, st, end, et) = if b.get(i) == Some(&b',') {
        i += 1;
        let (s, st) = posix_rule(b, &mut i)?;
        (b.get(i) == Some(&b',')).then_some(())?;
        i += 1;
        let (e, et) = posix_rule(b, &mut i)?;
        (s, st, e, et)
    } else {
        (RuleDay::Mwd(3, 2, 0), 7200, RuleDay::Mwd(11, 1, 0), 7200)
    };
    (i == b.len()).then_some(Posix { std, dst: Some((dst, start, st, end, et)) })
}

fn rule_day(day: RuleDay, year: i32) -> i64 {
    let jan1 = days_from_civil((year, 1, 1));
    match day {
        RuleDay::Julian1(n) => jan1 + n as i64 - 1 + i64::from(days_in_month(year, 2) == 29 && n >= 60),
        RuleDay::Julian0(n) => jan1 + n as i64,
        RuleDay::Mwd(m, w, d) => {
            let first = days_from_civil((year, m, 1));
            let sunday_based = (weekday(first) + 1) % 7;
            let mut day = first + ((d + 7 - sunday_based) % 7) as i64 + 7 * (w as i64 - 1);
            let last = first + days_in_month(year, m) as i64 - 1;
            while day > last {
                day -= 7;
            }
            day
        }
    }
}

impl Posix {
    fn offset_at(&self, t: i64) -> i32 {
        let Some((dst, s, st, e, et)) = self.dst else { return self.std };
        let year = date_of(t + self.std as i64).0;
        let start = rule_day(s, year) * DAY + st as i64 - self.std as i64;
        let end = rule_day(e, year) * DAY + et as i64 - dst as i64;
        let in_dst = if start < end { t >= start && t < end } else { !(t >= end && t < start) };
        if in_dst { dst } else { self.std }
    }
}

/// UTC offsets over time: transitions (UTC instant, offset east), then an optional POSIX rule.
#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    initial: i32,
    transitions: Vec<(i64, i32)>,
    rule: Option<Posix>,
}

static UNSUPPORTED_LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static UTC: Zone = Zone { initial: 0, transitions: Vec::new(), rule: None };

fn be32(b: &[u8], at: usize) -> Option<i64> {
    Some(i32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as i64)
}

fn be64(b: &[u8], at: usize) -> Option<i64> {
    Some(i64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// isutcnt, isstdcnt, leapcnt, timecnt, typecnt, charcnt (RFC 8536).
fn tzif_counts(b: &[u8], at: usize) -> Option<[usize; 6]> {
    let mut c = [0usize; 6];
    for (k, slot) in c.iter_mut().enumerate() {
        *slot = be32(b, at + 20 + 4 * k)? as u32 as usize;
    }
    Some(c)
}

fn tzif_block(b: &[u8], at: usize, c: [usize; 6], tsize: usize) -> Option<(Zone, usize)> {
    let [isut, isstd, leap, timecnt, typecnt, charcnt] = c;
    if typecnt == 0 {
        return None;
    }
    let idx = at + timecnt * tsize;
    let types = idx + timecnt;
    let end = types + typecnt * 6 + charcnt + leap * (tsize + 4) + isstd + isut;
    if b.len() < end {
        return None;
    }
    let offset = |k: usize| be32(b, types + k * 6).map(|v| v as i32);
    let mut transitions = Vec::with_capacity(timecnt);
    for k in 0..timecnt {
        let t = if tsize == 8 { be64(b, at + k * 8)? } else { be32(b, at + k * 4)? };
        let ty = b[idx + k] as usize;
        if ty >= typecnt {
            return None;
        }
        transitions.push((t, offset(ty)?));
    }
    Some((Zone { initial: offset(0)?, transitions, rule: None }, end))
}

impl Zone {
    pub fn utc() -> Zone {
        UTC.clone()
    }

    pub fn fixed(offset: i32) -> Zone {
        Zone { initial: offset, transitions: Vec::new(), rule: None }
    }

    pub fn from_posix(s: &str) -> Option<Zone> {
        let rule = parse_posix(s)?;
        Some(Zone { initial: rule.std, transitions: Vec::new(), rule: Some(rule) })
    }

    /// A TZif file (RFC 8536), version 1 to 4; the v2+ footer covers times after the last transition.
    pub fn from_tzif(b: &[u8]) -> Option<Zone> {
        if b.get(0..4)? != b"TZif" {
            return None;
        }
        let v1 = tzif_counts(b, 0)?;
        if *b.get(4)? < b'2' {
            return tzif_block(b, 44, v1, 4).map(|(z, _)| z);
        }
        let at = 44 + v1[3] * 5 + v1[4] * 6 + v1[5] + v1[2] * 8 + v1[1] + v1[0];
        if b.get(at..at + 4)? != b"TZif" {
            return None;
        }
        let (mut zone, end) = tzif_block(b, at + 44, tzif_counts(b, at)?, 8)?;
        let footer = b.get(end..).unwrap_or(&[]);
        if footer.first() == Some(&b'\n')
            && let Some(close) = footer[1..].iter().position(|c| *c == b'\n')
            && let Ok(s) = std::str::from_utf8(&footer[1..1 + close])
            && !s.is_empty()
        {
            zone.rule = parse_posix(s);
        }
        Some(zone)
    }

    /// A VTIMEZONE's STANDARD/DAYLIGHT observances, expanded up to the end of `until_year`.
    pub fn from_vtimezone(c: &Component, until_year: i32) -> Option<Zone> {
        let horizon = wall((until_year, 12, 31), DAY - 1);
        let mut onsets: Vec<(i64, i32, i32)> = Vec::new();
        for obs in c.children.iter().filter(|o| o.name == "STANDARD" || o.name == "DAYLIGHT") {
            let (Some(from), Some(to)) = (
                obs.prop("TZOFFSETFROM").and_then(|p| parse_utc_offset(&p.value)),
                obs.prop("TZOFFSETTO").and_then(|p| parse_utc_offset(&p.value)),
            ) else {
                continue;
            };
            let Some(start) = obs.prop("DTSTART").and_then(|p| Time::parse(&p.value, None, false)) else { continue };
            let as_wall = |t: &Time| match t {
                Time::Date(d) => wall(*d, 0),
                Time::Utc(u) => u + from as i64,
                Time::Floating(w) | Time::Zoned(w, _) => *w,
            };
            let start = as_wall(&start);
            let mut walls = match obs.prop("RRULE").and_then(|p| RRule::parse(&p.value)) {
                Some(rule) => {
                    let until = rule.until.as_ref().map(|u| match u {
                        Time::Date(d) => wall(*d, DAY - 1),
                        t => as_wall(t),
                    });
                    rrule_starts(&rule, start, until, start, horizon)
                }
                None => vec![start],
            };
            walls.extend(obs.all("RDATE").flat_map(Time::of).map(|t| as_wall(&t)));
            onsets.extend(walls.into_iter().map(|w| (w - from as i64, from, to)));
        }
        onsets.sort_by_key(|o| o.0);
        let first = onsets.first()?;
        Some(Zone { initial: first.1, transitions: onsets.iter().map(|o| (o.0, o.2)).collect(), rule: None })
    }

    /// An IANA name from `$TZDIR` or /usr/share/zoneinfo; libical-style prefixes
    /// ("/freeassociation.sourceforge.net/Tzfile/Europe/London") are peeled off.
    pub fn named(tzid: &str) -> Option<Zone> {
        let tzid = tzid.trim().trim_matches('"');
        if matches!(tzid, "UTC" | "GMT" | "Z" | "Etc/UTC" | "Etc/GMT") {
            return Some(Zone::utc());
        }
        let dir = std::env::var_os("TZDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/usr/share/zoneinfo"));
        let mut name = tzid;
        for _ in 0..4 {
            let safe = !name.is_empty()
                && !name.starts_with('/')
                && name.split('/').all(|seg| !seg.is_empty() && seg != "." && seg != "..")
                && name.chars().all(|c| c.is_ascii_alphanumeric() || "/_-+".contains(c));
            if safe
                && let Ok(bytes) = std::fs::read(dir.join(name))
                && let Some(zone) = Zone::from_tzif(&bytes)
            {
                return Some(zone);
            }
            match name.trim_start_matches('/').split_once('/') {
                Some((_, rest)) => name = rest,
                None => break,
            }
        }
        None
    }

    /// The process's zone: `$TZ` (a path, a name or a POSIX string), else /etc/localtime, else UTC.
    pub fn local() -> Zone {
        let from_file = |p: &str| std::fs::read(p).ok().and_then(|b| Zone::from_tzif(&b));
        match std::env::var("TZ") {
            Ok(tz) if !tz.is_empty() => {
                let tz = tz.strip_prefix(':').unwrap_or(&tz);
                if tz.starts_with('/') { from_file(tz) } else { Zone::named(tz).or_else(|| Zone::from_posix(tz)) }
            }
            _ => from_file("/etc/localtime"),
        }
        .unwrap_or_else(Zone::utc)
    }

    /// Seconds east of UTC at the UTC instant `t`.
    pub fn offset_at(&self, t: i64) -> i32 {
        let n = self.transitions.partition_point(|(at, _)| *at <= t);
        match (&self.rule, n) {
            (Some(rule), _) if self.transitions.is_empty() || n == self.transitions.len() => rule.offset_at(t),
            (_, 0) => self.initial,
            (_, n) => self.transitions[n - 1].1,
        }
    }

    pub fn to_local(&self, utc: i64) -> i64 {
        utc + self.offset_at(utc) as i64
    }

    /// Wall time to UTC: the earlier instant when ambiguous; inside a gap, the offset from
    /// before the gap, which moves the time forward (RFC 5545 §3.3.5).
    pub fn from_local(&self, wall: i64) -> i64 {
        let before = self.offset_at(wall - DAY) as i64;
        let after = self.offset_at(wall + DAY) as i64;
        [wall - before, wall - after].into_iter().filter(|t| self.to_local(*t) == wall).min().unwrap_or(wall - before)
    }
}

// ---- Events ----

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub uid: String,
    /// RECURRENCE-ID's value as written ("" for a master); EDS names detached instances by it.
    pub rid: String,
    pub recurrence_id: Option<Time>,
    pub start: Time,
    pub end: Option<Time>,
    pub duration: Option<Duration>,
    pub summary: String,
    pub location: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub rrule: Option<RRule>,
    pub rdates: Vec<Time>,
    pub exdates: Vec<Time>,
    pub cancelled: bool,
}

impl Event {
    pub fn from_component(c: &Component) -> Option<Event> {
        if c.name != "VEVENT" {
            return None;
        }
        let text = |n: &str| c.prop(n).map(|p| unescape(&p.value)).filter(|s| !s.trim().is_empty());
        let first = |n: &str| c.prop(n).and_then(|p| Time::of(p).into_iter().next());
        let rid = c.prop("RECURRENCE-ID");
        Some(Event {
            uid: c.prop("UID").map(|p| p.value.trim().to_string()).unwrap_or_default(),
            rid: rid.map(|p| p.value.trim().to_string()).unwrap_or_default(),
            recurrence_id: first("RECURRENCE-ID"),
            start: first("DTSTART")?,
            end: first("DTEND"),
            duration: c.prop("DURATION").and_then(|p| parse_duration(&p.value)),
            summary: text("SUMMARY").unwrap_or_default(),
            location: text("LOCATION"),
            description: text("DESCRIPTION"),
            url: c.prop("URL").map(|p| p.value.trim().to_string()).filter(|s| !s.is_empty()),
            rrule: c.prop("RRULE").and_then(|p| RRule::parse(&p.value)),
            rdates: c.all("RDATE").flat_map(Time::of).collect(),
            exdates: c.all("EXDATE").flat_map(Time::of).collect(),
            cancelled: c.prop("STATUS").is_some_and(|p| p.value.trim().eq_ignore_ascii_case("CANCELLED")),
        })
    }

    /// Every TZID the event's times name.
    pub fn tzids(&self) -> impl Iterator<Item = &str> {
        [&self.start].into_iter().chain(&self.end).chain(&self.recurrence_id).chain(&self.rdates).chain(&self.exdates).filter_map(Time::tzid)
    }
}

/// Every VEVENT, and every VTIMEZONE by TZID, in `text` at any depth.
pub fn parse_calendar(text: &str) -> (Vec<Event>, Vec<(String, Component)>) {
    fn walk(c: &Component, events: &mut Vec<Event>, zones: &mut Vec<(String, Component)>) {
        match c.name.as_str() {
            "VEVENT" => events.extend(Event::from_component(c)),
            "VTIMEZONE" => {
                if let Some(id) = c.prop("TZID") {
                    zones.push((id.value.trim().to_string(), c.clone()));
                }
            }
            _ => c.children.iter().for_each(|child| walk(child, events, zones)),
        }
    }
    let (mut events, mut zones) = (Vec::new(), Vec::new());
    parse(text).iter().for_each(|c| walk(c, &mut events, &mut zones));
    (events, zones)
}

/// One instance, in local wall seconds; all-day instances keep their dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Occurrence {
    /// Index into the expanded events.
    pub index: usize,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
}

#[derive(Clone, Copy)]
enum Frame<'a> {
    AllDay,
    Zone(&'a Zone),
}

struct Ctx<'a> {
    zones: &'a HashMap<String, Zone>,
    local: &'a Zone,
}

impl<'a> Ctx<'a> {
    /// An unresolved TZID behaves as floating (local) time.
    fn zone(&self, id: &str) -> &'a Zone {
        self.zones.get(id).unwrap_or(self.local)
    }

    fn utc(&self, t: &Time) -> Option<i64> {
        match t {
            Time::Date(_) => None,
            Time::Floating(w) => Some(self.local.from_local(*w)),
            Time::Utc(u) => Some(*u),
            Time::Zoned(w, id) => Some(self.zone(id).from_local(*w)),
        }
    }

    fn frame(&self, t: &Time) -> Frame<'a> {
        match t {
            Time::Date(_) => Frame::AllDay,
            Time::Floating(_) => Frame::Zone(self.local),
            Time::Utc(_) => Frame::Zone(&UTC),
            Time::Zoned(_, id) => Frame::Zone(self.zone(id)),
        }
    }

    /// `t` as wall seconds in `frame`.
    fn wall_in(&self, t: &Time, frame: Frame) -> i64 {
        match (t, self.utc(t), frame) {
            (Time::Date(d), _, _) => wall(*d, 0),
            (Time::Floating(w), _, Frame::Zone(z)) if std::ptr::eq(z, self.local) => *w,
            (Time::Zoned(w, id), _, Frame::Zone(z)) if std::ptr::eq(z, self.zone(id)) => *w,
            (_, Some(u), Frame::AllDay) => self.local.to_local(u),
            (_, Some(u), Frame::Zone(z)) => z.to_local(u),
            (_, None, _) => 0,
        }
    }

    fn same_instance(&self, t: &Time, start: i64, frame: Frame) -> bool {
        match (t, frame) {
            (Time::Date(d), _) => date_of(start) == *d,
            (_, Frame::AllDay) => date_of(self.wall_in(t, frame)) == date_of(start),
            _ => self.wall_in(t, frame) == start,
        }
    }

    fn occurrences(&self, ev: &Event, index: usize, masked: Option<&[&Time]>, from: i64, to: i64, out: &mut Vec<Occurrence>) {
        let frame = self.frame(&ev.start);
        let all_day = matches!(frame, Frame::AllDay);
        let s = self.wall_in(&ev.start, frame);
        // DTEND gives every instance the same exact length; DURATION's days are nominal, so
        // across a DST change "P1D" ends at the same wall time the next day.
        let (days, exact) = match (&ev.end, ev.duration) {
            (Some(e), _) if all_day => (0, self.wall_in(e, frame) - s),
            (Some(e), _) => (0, self.utc(e).zip(self.utc(&ev.start)).map_or(0, |(a, b)| a - b)),
            (None, Some(d)) => (d.days, d.secs),
            (None, None) if all_day => (1, 0),
            (None, None) => (0, 0),
        };
        let dur = (days * DAY + exact).max(0);
        let to_frame = |w: i64| match frame {
            Frame::AllDay => w,
            Frame::Zone(z) => z.to_local(self.local.from_local(w)),
        };
        let (lo, hi) = (to_frame(from) - dur - 2 * DAY, to_frame(to) + 2 * DAY);
        let mut starts = match (&ev.rrule, masked) {
            (Some(rule), Some(_)) => {
                let until = rule.until.as_ref().map(|u| match u {
                    Time::Date(d) => wall(*d, DAY - 1),
                    t => self.wall_in(t, frame),
                });
                rrule_starts(rule, s, until, lo, hi)
            }
            _ => vec![s],
        };
        if masked.is_some() {
            starts.extend(ev.rdates.iter().map(|t| self.wall_in(t, frame)));
        }
        starts.sort_unstable();
        starts.dedup();
        for sw in starts {
            if let Some(masked) = masked
                && ev.exdates.iter().chain(masked.iter().copied()).any(|t| self.same_instance(t, sw, frame))
            {
                continue;
            }
            let (start, end) = match frame {
                Frame::AllDay => (sw, sw + dur),
                Frame::Zone(z) => {
                    let u = z.from_local(sw);
                    let end = (z.from_local(sw + days * DAY) + exact).max(u);
                    (self.local.to_local(u), self.local.to_local(end))
                }
            };
            if start < to && (end > from || start >= from) {
                out.push(Occurrence { index, start, end, all_day });
            }
        }
    }
}

/// Every instance overlapping `[from, to)` (local wall seconds). Detached instances
/// (RECURRENCE-ID) replace the master's occurrence they name; cancelled ones only remove it.
pub fn expand(events: &[Event], zones: &HashMap<String, Zone>, local: &Zone, from: i64, to: i64) -> Vec<Occurrence> {
    let cx = Ctx { zones, local };
    let mut out = Vec::new();
    for (i, ev) in events.iter().enumerate() {
        if ev.recurrence_id.is_some() {
            if !ev.cancelled {
                cx.occurrences(ev, i, None, from, to, &mut out);
            }
            continue;
        }
        if ev.cancelled {
            continue;
        }
        if let Some(rule) = ev.rrule.as_ref().filter(|r| !r.supported())
            && !UNSUPPORTED_LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            tracing::debug!("calendar: {} uses {}, which are not expanded; showing its first occurrence only", ev.uid, rule.unsupported.join(", "));
        }
        let masked: Vec<&Time> = events.iter().filter(|o| o.uid == ev.uid).filter_map(|o| o.recurrence_id.as_ref()).collect();
        cx.occurrences(ev, i, Some(&masked), from, to, &mut out);
    }
    out.sort_by_key(|o| (o.start, o.index));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NY_POSIX: &str = "EST5EDT,M3.2.0,M11.1.0";

    fn event(text: &str) -> Event {
        parse_calendar(text).0.into_iter().next().expect("one VEVENT")
    }

    fn zones(pairs: &[(&str, Zone)]) -> HashMap<String, Zone> {
        pairs.iter().map(|(k, z)| (k.to_string(), z.clone())).collect()
    }

    fn at(date: Date, h: i64, m: i64) -> i64 {
        wall(date, h * 3600 + m * 60)
    }

    #[test]
    fn civil_round_trip_and_weekday() {
        for z in [-800_000, -1, 0, 1, 20_000, 20_784, 2_000_000] {
            assert_eq!(days_from_civil(civil_from_days(z)), z);
        }
        assert_eq!(days_from_civil((1970, 1, 1)), 0);
        assert_eq!(weekday(days_from_civil((2026, 11, 27))), 4, "a Friday");
        assert_eq!(weekday(days_from_civil((2000, 1, 1))), 5, "a Saturday");
        assert_eq!(hm(at((2026, 11, 27), 9, 5)), "09:05");
    }

    #[test]
    fn unfolds_crlf_and_lf_continuations() {
        let lines = unfold("BEGIN:VEVENT\r\nSUMMARY:Design re\r\n view of\r\n\t the orb\r\nEND:VEVENT\n");
        assert_eq!(lines, vec!["BEGIN:VEVENT", "SUMMARY:Design review of the orb", "END:VEVENT"]);
        assert_eq!(unfold("DESCRIPTION:caf\n é"), vec!["DESCRIPTION:café"]);
    }

    #[test]
    fn content_lines_with_quoted_params() {
        let p = parse_line(r#"DTSTART;TZID="America/New_York":20261127T090000"#).unwrap();
        assert_eq!((p.name.as_str(), p.param("TZID"), p.value.as_str()), ("DTSTART", Some("America/New_York"), "20261127T090000"));
        let p = parse_line(r#"attendee;CN="Doe, Jane: PM";ROLE=REQ-PARTICIPANT:mailto:j@x.org"#).unwrap();
        assert_eq!(p.name, "ATTENDEE");
        assert_eq!(p.param("CN"), Some("Doe, Jane: PM"));
        assert_eq!(p.value, "mailto:j@x.org");
        assert_eq!(parse_line("no colon here"), None);
    }

    #[test]
    fn parses_events_without_alarm_bleed() {
        let ev = event(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:abc\r\nDTSTART:20261127T150000Z\r\nDTEND:20261127T154500Z\r\n\
             SUMMARY:Design\\, review\r\nLOCATION:Room 4\\; east\r\nDESCRIPTION:Line one\\nLine two\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:Reminder\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        );
        assert_eq!(ev.uid, "abc");
        assert_eq!(ev.summary, "Design, review");
        assert_eq!(ev.location.as_deref(), Some("Room 4; east"));
        assert_eq!(ev.description.as_deref(), Some("Line one\nLine two"));
        assert_eq!(ev.start, Time::Utc(at((2026, 11, 27), 15, 0)));
        assert_eq!(ev.end, Some(Time::Utc(at((2026, 11, 27), 15, 45))));
    }

    #[test]
    fn times_all_day_utc_floating_and_zoned() {
        let p = |l: &str| Time::of(&parse_line(l).unwrap());
        assert_eq!(p("DTSTART;VALUE=DATE:20261128"), vec![Time::Date((2026, 11, 28))]);
        assert_eq!(p("DTSTART:20261128"), vec![Time::Date((2026, 11, 28))]);
        assert_eq!(p("DTSTART:20261128T183000Z"), vec![Time::Utc(at((2026, 11, 28), 18, 30))]);
        assert_eq!(p("DTSTART:20261128T183000"), vec![Time::Floating(at((2026, 11, 28), 18, 30))]);
        assert_eq!(p("DTSTART;TZID=Europe/Berlin:20261128T183000"), vec![Time::Zoned(at((2026, 11, 28), 18, 30), "Europe/Berlin".into())]);
        assert_eq!(p("EXDATE:20261201T090000Z,20261208T090000Z").len(), 2);
        assert_eq!(p("RDATE;VALUE=PERIOD:20261201T090000Z/PT1H"), vec![Time::Utc(at((2026, 12, 1), 9, 0))]);
        assert!(p("DTSTART:20261131T090000").is_empty(), "no November 31");
    }

    #[test]
    fn durations() {
        let d = |days, secs| Some(Duration { days, secs });
        assert_eq!(parse_duration("PT1H30M"), d(0, 5400));
        assert_eq!(parse_duration("P1D"), d(1, 0));
        assert_eq!(parse_duration("P2W"), d(14, 0));
        assert_eq!(parse_duration("-PT15M"), d(0, -900));
        assert_eq!(parse_duration("P1DT2H"), d(1, 7200));
        assert_eq!(parse_duration("PT"), None);
        assert_eq!(parse_duration("P1H"), None);
    }

    #[test]
    fn nominal_days_span_dst_in_wall_time() {
        let (events, _) = parse_calendar(
            "BEGIN:VEVENT\r\nUID:d\r\nDTSTART;TZID=America/New_York:20260307T120000\r\nDURATION:P1D\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:h\r\nDTSTART;TZID=America/New_York:20260307T120000\r\nDURATION:PT24H\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:e\r\nDTSTART;TZID=America/New_York:20260307T120000\r\nDTEND;TZID=America/New_York:20260308T120000\r\nEND:VEVENT\r\n",
        );
        let z = zones(&[("America/New_York", Zone::from_posix(NY_POSIX).unwrap())]);
        let occ = expand(&events, &z, &Zone::utc(), at((2026, 3, 1), 0, 0), at((2026, 3, 31), 0, 0));
        let span = |uid: &str| occ.iter().find(|o| events[o.index].uid == uid).map(|o| (o.start, o.end)).unwrap();
        assert_eq!(span("d"), (at((2026, 3, 7), 17, 0), at((2026, 3, 8), 16, 0)), "P1D ends at 12:00 EDT, 23 h later");
        assert_eq!(span("h"), (at((2026, 3, 7), 17, 0), at((2026, 3, 8), 17, 0)), "PT24H is exact");
        assert_eq!(span("e"), (at((2026, 3, 7), 17, 0), at((2026, 3, 8), 16, 0)));
    }

    #[test]
    fn posix_rules_northern_and_southern() {
        let ny = Zone::from_posix(NY_POSIX).unwrap();
        let utc = |d: Date, h: i64| wall(d, h * 3600);
        assert_eq!(ny.offset_at(utc((2026, 1, 15), 12)), -5 * 3600);
        assert_eq!(ny.offset_at(utc((2026, 7, 15), 12)), -4 * 3600);
        // 2026-03-08 02:00 EST = 07:00 UTC.
        assert_eq!(ny.offset_at(utc((2026, 3, 8), 7) - 1), -5 * 3600);
        assert_eq!(ny.offset_at(utc((2026, 3, 8), 7)), -4 * 3600);
        let syd = Zone::from_posix("AEST-10AEDT,M10.1.0,M4.1.0/3").unwrap();
        assert_eq!(syd.offset_at(utc((2026, 1, 15), 0)), 11 * 3600);
        assert_eq!(syd.offset_at(utc((2026, 7, 15), 0)), 10 * 3600);
        let fixed = Zone::from_posix("EAT-3").unwrap();
        assert_eq!(fixed.offset_at(0), 3 * 3600);
        assert_eq!(Zone::from_posix("<+0530>-5:30").unwrap().offset_at(0), 5 * 3600 + 1800);
        assert!(Zone::from_posix("garbage,,").is_none());
    }

    #[test]
    fn local_to_utc_in_gaps_and_overlaps() {
        let ny = Zone::from_posix(NY_POSIX).unwrap();
        // Spring forward: 02:30 does not exist and becomes 03:30 EDT (07:30 UTC).
        assert_eq!(ny.from_local(at((2026, 3, 8), 2, 30)), at((2026, 3, 8), 7, 30));
        // Fall back: 01:30 happens twice; the first (EDT, 05:30 UTC) wins.
        assert_eq!(ny.from_local(at((2026, 11, 1), 1, 30)), at((2026, 11, 1), 5, 30));
        assert_eq!(ny.from_local(at((2026, 11, 27), 9, 0)), at((2026, 11, 27), 14, 0));
    }

    fn tzif_v2(transitions: &[(i64, u8)], types: &[(i32, bool)], footer: &str) -> Vec<u8> {
        let header = |time: usize, typ: usize, chars: usize| {
            let mut h = b"TZif2".to_vec();
            h.extend([0u8; 15]);
            for c in [0, 0, 0, time, typ, chars] {
                h.extend((c as u32).to_be_bytes());
            }
            h
        };
        let mut b = header(0, 1, 1);
        b.extend([0, 0, 0, 0, 0, 0, 0]);
        b.extend(header(transitions.len(), types.len(), 1));
        transitions.iter().for_each(|(t, _)| b.extend(t.to_be_bytes()));
        transitions.iter().for_each(|(_, i)| b.push(*i));
        for (off, dst) in types {
            b.extend(off.to_be_bytes());
            b.extend([*dst as u8, 0]);
        }
        b.push(0);
        b.extend(format!("\n{footer}\n").bytes());
        b
    }

    #[test]
    fn tzif_transitions_then_footer() {
        let first = at((2007, 3, 11), 7, 0);
        let second = at((2007, 11, 4), 6, 0);
        let bytes = tzif_v2(&[(first, 1), (second, 0)], &[(-5 * 3600, false), (-4 * 3600, true)], NY_POSIX);
        let zone = Zone::from_tzif(&bytes).unwrap();
        assert_eq!(zone.offset_at(first - 1), -5 * 3600, "type 0 before the first transition");
        assert_eq!(zone.offset_at(first), -4 * 3600);
        assert_eq!(zone.offset_at(second), -5 * 3600);
        assert_eq!(zone.offset_at(at((2030, 7, 1), 12, 0)), -4 * 3600, "the footer after the table");
        assert!(Zone::from_tzif(b"TZif2 truncated").is_none());
        assert!(Zone::from_tzif(b"not a tzif file at all, really not, no no no no").is_none());
    }

    const VTZ_NY: &str = "BEGIN:VTIMEZONE\r\nTZID:Eastern Standard Time\r\n\
        BEGIN:STANDARD\r\nDTSTART:16011104T020000\r\nRRULE:FREQ=YEARLY;BYDAY=1SU;BYMONTH=11\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nEND:STANDARD\r\n\
        BEGIN:DAYLIGHT\r\nDTSTART:16010311T020000\r\nRRULE:FREQ=YEARLY;BYDAY=2SU;BYMONTH=3\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\nEND:DAYLIGHT\r\n\
        END:VTIMEZONE\r\n";

    #[test]
    fn vtimezone_observances() {
        let (_, tzs) = parse_calendar(VTZ_NY);
        assert_eq!(tzs[0].0, "Eastern Standard Time");
        let zone = Zone::from_vtimezone(&tzs[0].1, 2100).unwrap();
        assert_eq!(zone.offset_at(at((2026, 1, 15), 12, 0)), -5 * 3600);
        assert_eq!(zone.offset_at(at((2026, 7, 15), 12, 0)), -4 * 3600);
        assert_eq!(zone.offset_at(at((2026, 3, 8), 7, 0)), -4 * 3600);
        assert_eq!(zone.offset_at(at((2026, 3, 8), 7, 0) - 1), -5 * 3600);
    }

    fn starts(rule: &str, start: i64, from: i64, to: i64) -> Vec<Date> {
        let rule = RRule::parse(rule).unwrap();
        let until = rule.until.as_ref().map(|u| match u {
            Time::Date(d) => wall(*d, DAY - 1),
            Time::Utc(w) | Time::Floating(w) | Time::Zoned(w, _) => *w,
        });
        rrule_starts(&rule, start, until, from, to).into_iter().map(date_of).collect()
    }

    #[test]
    fn daily_count_and_interval() {
        let s = at((2026, 11, 27), 9, 0);
        let far = at((2030, 1, 1), 0, 0);
        assert_eq!(starts("FREQ=DAILY;COUNT=3", s, s, far), vec![(2026, 11, 27), (2026, 11, 28), (2026, 11, 29)]);
        assert_eq!(starts("FREQ=DAILY;INTERVAL=10;COUNT=3", s, s, far), vec![(2026, 11, 27), (2026, 12, 7), (2026, 12, 17)]);
        // COUNT still counts the occurrences before the window.
        assert_eq!(starts("FREQ=DAILY;COUNT=5", s, at((2026, 11, 30), 0, 0), far), vec![(2026, 11, 30), (2026, 12, 1)]);
        assert_eq!(starts("FREQ=DAILY;UNTIL=20261129", s, s, far).len(), 3, "a date UNTIL is inclusive");
    }

    #[test]
    fn weekly_byday_until_and_wkst() {
        let s = at((2026, 11, 2), 18, 30);
        let far = at((2030, 1, 1), 0, 0);
        assert_eq!(
            starts("FREQ=WEEKLY;BYDAY=MO,WE,FR;UNTIL=20261109T235959Z", s, s, far),
            vec![(2026, 11, 2), (2026, 11, 4), (2026, 11, 6), (2026, 11, 9)]
        );
        // RFC 5545's WKST example: the same rule gives different sets for WKST=MO and SU.
        let s = at((1997, 8, 5), 9, 0);
        assert_eq!(
            starts("FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO", s, s, far),
            vec![(1997, 8, 5), (1997, 8, 10), (1997, 8, 19), (1997, 8, 24)]
        );
        assert_eq!(
            starts("FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=SU", s, s, far),
            vec![(1997, 8, 5), (1997, 8, 17), (1997, 8, 19), (1997, 8, 31)]
        );
    }

    #[test]
    fn weekly_without_count_skips_ahead() {
        let s = at((2010, 1, 4), 10, 0);
        let from = at((2026, 11, 23), 0, 0);
        let got = starts("FREQ=WEEKLY", s, from, at((2026, 12, 7), 0, 0));
        assert_eq!(got, vec![(2026, 11, 23), (2026, 11, 30)]);
    }

    #[test]
    fn monthly_and_yearly_rules() {
        let far = at((2030, 1, 1), 0, 0);
        let s = at((2026, 1, 30), 16, 0);
        assert_eq!(starts("FREQ=MONTHLY;BYDAY=-1FR;COUNT=3", s, s, far), vec![(2026, 1, 30), (2026, 2, 27), (2026, 3, 27)]);
        assert_eq!(starts("FREQ=MONTHLY;COUNT=3", s, s, far), vec![(2026, 1, 30), (2026, 3, 30), (2026, 4, 30)], "no February 30");
        let s = at((2026, 1, 30), 9, 0);
        assert_eq!(
            starts("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=3", s, s, far),
            vec![(2026, 1, 30), (2026, 2, 27), (2026, 3, 31)]
        );
        assert_eq!(starts("FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=2", at((2026, 2, 28), 9, 0), 0, far), vec![(2026, 2, 28), (2026, 3, 31)]);
        let s = at((2024, 2, 29), 0, 0);
        assert_eq!(starts("FREQ=YEARLY;COUNT=2", s, s, at((2040, 1, 1), 0, 0)), vec![(2024, 2, 29), (2028, 2, 29)]);
        let s = at((2026, 11, 26), 12, 0);
        assert_eq!(starts("FREQ=YEARLY;BYMONTH=11;BYDAY=4TH;COUNT=2", s, s, far), vec![(2026, 11, 26), (2027, 11, 25)]);
        assert_eq!(RRule::parse("FREQ=YEARLY;BYWEEKNO=20").unwrap().unsupported, vec!["BYWEEKNO"]);
        assert_eq!(starts("FREQ=YEARLY;BYWEEKNO=20", s, s, far), vec![(2026, 11, 26)], "unsupported parts give DTSTART only");
        assert!(RRule::parse("INTERVAL=2").is_none());
    }

    fn local_eat() -> Zone {
        Zone::fixed(3 * 3600)
    }

    #[test]
    fn exdate_rdate_and_detached_instances() {
        let text = "BEGIN:VCALENDAR\r\n\
            BEGIN:VEVENT\r\nUID:standup\r\nDTSTART:20261123T060000Z\r\nDTEND:20261123T061500Z\r\nSUMMARY:Standup\r\n\
            RRULE:FREQ=DAILY;COUNT=7\r\nEXDATE:20261125T060000Z\r\nRDATE:20261201T060000Z\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:standup\r\nRECURRENCE-ID:20261126T060000Z\r\nDTSTART:20261126T070000Z\r\nDTEND:20261126T071500Z\r\nSUMMARY:Standup (late)\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:standup\r\nRECURRENCE-ID:20261127T060000Z\r\nDTSTART:20261127T060000Z\r\nSTATUS:CANCELLED\r\nEND:VEVENT\r\n\
            END:VCALENDAR\r\n";
        let (events, _) = parse_calendar(text);
        assert_eq!(events[1].rid, "20261126T060000Z");
        let local = local_eat();
        let occ = expand(&events, &HashMap::new(), &local, at((2026, 11, 1), 0, 0), at((2026, 12, 31), 0, 0));
        let got: Vec<(Date, String, &str)> = occ.iter().map(|o| (date_of(o.start), hm(o.start), events[o.index].summary.as_str())).collect();
        assert_eq!(
            got,
            vec![
                ((2026, 11, 23), "09:00".into(), "Standup"),
                ((2026, 11, 24), "09:00".into(), "Standup"),
                ((2026, 11, 26), "10:00".into(), "Standup (late)"),
                ((2026, 11, 28), "09:00".into(), "Standup"),
                ((2026, 11, 29), "09:00".into(), "Standup"),
                ((2026, 12, 1), "09:00".into(), "Standup"),
            ]
        );
        assert_eq!(occ[0].end - occ[0].start, 900);
    }

    #[test]
    fn zoned_events_convert_to_local_across_dst() {
        let ev = event(
            "BEGIN:VEVENT\r\nUID:z\r\nDTSTART;TZID=America/New_York:20261020T090000\r\nDTEND;TZID=America/New_York:20261020T100000\r\n\
             RRULE:FREQ=WEEKLY;COUNT=4\r\nSUMMARY:Sync\r\nEND:VEVENT\r\n",
        );
        let z = zones(&[("America/New_York", Zone::from_posix(NY_POSIX).unwrap())]);
        let occ = expand(std::slice::from_ref(&ev), &z, &local_eat(), at((2026, 10, 1), 0, 0), at((2026, 12, 1), 0, 0));
        let got: Vec<String> = occ.iter().map(|o| format!("{:?} {}-{}", date_of(o.start), hm(o.start), hm(o.end))).collect();
        assert_eq!(
            got,
            vec![
                "(2026, 10, 20) 16:00-17:00",
                "(2026, 10, 27) 16:00-17:00",
                "(2026, 11, 3) 17:00-18:00",
                "(2026, 11, 10) 17:00-18:00",
            ],
            "09:00 New York stays 09:00 there; Nairobi sees it shift when New York leaves DST"
        );
    }

    #[test]
    fn exdate_in_the_events_zone() {
        let ev = event(
            "BEGIN:VEVENT\r\nUID:z\r\nDTSTART;TZID=Europe/Berlin:20261123T090000\r\nRRULE:FREQ=DAILY;COUNT=3\r\n\
             EXDATE;TZID=Europe/Berlin:20261124T090000\r\nEND:VEVENT\r\n",
        );
        let z = zones(&[("Europe/Berlin", Zone::from_posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap())]);
        let occ = expand(std::slice::from_ref(&ev), &z, &Zone::utc(), at((2026, 11, 1), 0, 0), at((2026, 12, 1), 0, 0));
        let got: Vec<(Date, String)> = occ.iter().map(|o| (date_of(o.start), hm(o.start))).collect();
        assert_eq!(got, vec![((2026, 11, 23), "08:00".into()), ((2026, 11, 25), "08:00".into())]);
    }

    #[test]
    fn floating_utc_and_all_day() {
        let local = local_eat();
        let (events, _) = parse_calendar(
            "BEGIN:VEVENT\r\nUID:f\r\nDTSTART:20261127T183000\r\nDURATION:PT30M\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:u\r\nDTSTART:20261127T120000Z\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:a\r\nDTSTART;VALUE=DATE:20261128\r\nDTEND;VALUE=DATE:20261130\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:b\r\nDTSTART;VALUE=DATE:20261202\r\nRRULE:FREQ=WEEKLY;COUNT=2\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:unknown\r\nDTSTART;TZID=Mars/Olympus:20261127T080000\r\nEND:VEVENT\r\n",
        );
        let occ = expand(&events, &HashMap::new(), &local, at((2026, 11, 1), 0, 0), at((2027, 1, 1), 0, 0));
        let by = |uid: &str| occ.iter().filter(|o| events[o.index].uid == uid).copied().collect::<Vec<_>>();
        assert_eq!(by("f")[0].start, at((2026, 11, 27), 18, 30), "floating keeps its wall time");
        assert_eq!(by("f")[0].end - by("f")[0].start, 1800);
        assert_eq!(by("u")[0].start, at((2026, 11, 27), 15, 0), "UTC 12:00 is 15:00 at +3");
        let a = by("a")[0];
        assert!(a.all_day);
        assert_eq!((date_of(a.start), date_of(a.end)), ((2026, 11, 28), (2026, 11, 30)));
        let b: Vec<Date> = by("b").iter().map(|o| date_of(o.start)).collect();
        assert_eq!(b, vec![(2026, 12, 2), (2026, 12, 9)]);
        assert_eq!(by("b")[0].end - by("b")[0].start, DAY, "an all-day event without DTEND lasts one day");
        assert_eq!(by("unknown")[0].start, at((2026, 11, 27), 8, 0), "an unresolved TZID is floating");
    }

    #[test]
    fn window_filtering_keeps_overlaps() {
        let ev = event("BEGIN:VEVENT\r\nUID:x\r\nDTSTART:20261130T200000Z\r\nDTEND:20261201T020000Z\r\nEND:VEVENT\r\n");
        let local = Zone::utc();
        assert_eq!(expand(std::slice::from_ref(&ev), &HashMap::new(), &local, at((2026, 12, 1), 0, 0), at((2026, 12, 2), 0, 0)).len(), 1);
        assert!(expand(std::slice::from_ref(&ev), &HashMap::new(), &local, at((2026, 12, 2), 0, 0), at((2026, 12, 3), 0, 0)).is_empty());
    }
}
