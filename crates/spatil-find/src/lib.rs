//! One search for everything: a source keeps a shelf of entries, and a question is asked of any of them.

mod fold;
mod slips;

use std::cmp::Ordering;

use memchr::memmem::Finder;

use slips::Typo;

pub use fold::fold;

/// Between two names or two words of an entry, between its names and its words, and at its end.
const NEXT: char = '\u{1}';
const WORDS: char = '\u{2}';
const END: char = '\u{3}';
/// With fewer answers than this, typing mistakes are forgiven.
const FEW: usize = 3;

/// In the order they come where nothing else decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Window,
    App,
    Workspace,
    Panel,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Window, Self::App, Self::Workspace, Self::Panel];
}

/// Something that can be found.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub kind: Kind,
    /// Any of them can be typed for it.
    pub names: Vec<String>,
    /// What else it is about. They count from the start of a word, and after every name.
    pub words: Vec<String>,
    /// The app it belongs to, by id.
    pub app: Option<String>,
    /// When it was made or last used, in milliseconds since 1970.
    pub at: Option<u64>,
    /// How much you use it.
    pub weight: f32,
}

/// What is asked for. Whatever is left empty is not asked.
#[derive(Debug, Clone, Default)]
pub struct Question<'a> {
    pub text: &'a str,
    pub kinds: &'a [Kind],
    pub app: Option<&'a str>,
    pub since: Option<u64>,
    pub until: Option<u64>,
    /// How many answers are wanted; 0 for all.
    pub most: usize,
    /// Forgive typing mistakes in names when little else fits.
    pub forgiving: bool,
}

/// How well an entry fits, the best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// A name starts with it.
    Starts,
    /// A word of a name does.
    Word,
    /// Its words start words of the names, in another order or apart.
    Apart,
    /// It is somewhere in a name.
    Within,
    /// One of the other words starts with it.
    About,
    /// With a typing mistake.
    Slip,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit<K> {
    pub key: K,
    pub fit: Fit,
    kind: Kind,
    weight: f32,
    at: Option<u64>,
}

struct Slot<K> {
    key: K,
    kind: Kind,
    app: Option<Box<str>>,
    at: Option<u64>,
    weight: f32,
    /// How long its names are together, and whether there are several.
    names: usize,
    several: bool,
    end: usize,
}

/// The entries of one source, their folded text end to end in one buffer.
pub struct Shelf<K> {
    text: String,
    slots: Vec<Slot<K>>,
}

impl<K> Default for Shelf<K> {
    fn default() -> Self {
        Self { text: String::new(), slots: Vec::new() }
    }
}

/// What was typed, ready to be looked for.
struct Typed {
    whole: String,
    /// More than one word.
    parts: Vec<String>,
}

impl Typed {
    fn new(text: &str) -> Option<Self> {
        let whole = fold(&text.replace(|c: char| c.is_control() && !c.is_whitespace(), ""));
        let parts: Vec<String> = whole.split(' ').map(str::to_string).collect();
        (!whole.is_empty()).then_some(Self { parts: if parts.len() > 1 { parts } else { Vec::new() }, whole })
    }

    /// An entry without this doesn't fit.
    fn rarest(&self) -> &str {
        self.parts.iter().max_by_key(|part| part.len()).unwrap_or(&self.whole)
    }
}

/// Entries that fit, by their place on the shelf.
type Fits = Vec<(Fit, usize)>;

/// An entry as it is searched.
struct Text<'a> {
    whole: &'a str,
    names: usize,
    several: bool,
}

impl Text<'_> {
    fn fit(&self, typed: &Finder) -> Option<Fit> {
        let mut best = None;
        for at in typed.find_iter(self.whole.as_bytes()) {
            let before = self.whole[..at].chars().next_back();
            let starts_a_word = !before.is_some_and(char::is_alphanumeric);
            let fit = match before {
                _ if at >= self.names => match starts_a_word {
                    true => return Some(best.unwrap_or(Fit::About)),
                    false => continue,
                },
                None | Some(NEXT) => return Some(Fit::Starts),
                _ if starts_a_word => Fit::Word,
                _ => Fit::Within,
            };
            best = Some(best.map_or(fit, |best: Fit| best.min(fit)));
            // Only the start of another name is better.
            if best == Some(Fit::Word) && !self.several {
                break;
            }
        }
        best
    }

    /// Every part somewhere, in any order.
    fn fit_apart(&self, parts: &[Finder]) -> Option<Fit> {
        let worst = parts.iter().map(|part| self.fit(part)).collect::<Option<Vec<_>>>()?.into_iter().max()?;
        Some(worst.max(Fit::Apart))
    }
}

impl<K: Clone + PartialEq> Shelf<K> {
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.slots.clear();
    }

    /// Adds an entry, or changes the one with the same key where it stands.
    pub fn put(&mut self, key: K, entry: &Entry) {
        match self.slots.iter().position(|slot| slot.key == key) {
            Some(index) => {
                let after = self.text.split_off(self.slots[index].end);
                self.text.truncate(self.start(index));
                let was = std::mem::replace(&mut self.slots[index].end, 0);
                self.slots[index] = self.write(key, entry);
                let end = self.slots[index].end;
                self.slots[index + 1..].iter_mut().for_each(|slot| slot.end = slot.end - was + end);
                self.text.push_str(&after);
            }
            None => self.add(key, entry),
        }
    }

    /// Adds an entry whose key isn't there yet. Of two that fit alike, the one added first comes first.
    pub fn add(&mut self, key: K, entry: &Entry) {
        let slot = self.write(key, entry);
        self.slots.push(slot);
    }

    fn write(&mut self, key: K, entry: &Entry) -> Slot<K> {
        let start = self.text.len();
        self.write_all(&entry.names);
        let names = self.text.len() - start;
        self.text.push(WORDS);
        self.write_all(&entry.words);
        self.text.push(END);
        let app = entry.app.as_deref().map(Box::from);
        Slot { key, kind: entry.kind, app, at: entry.at, weight: entry.weight, names, several: entry.names.len() > 1, end: self.text.len() }
    }

    fn write_all(&mut self, list: &[String]) {
        for (i, text) in list.iter().enumerate() {
            if i > 0 {
                self.text.push(NEXT);
            }
            self.text.extend(fold(text).chars().filter(|c| !c.is_control()));
        }
    }

    pub fn remove(&mut self, key: &K) {
        let Some(index) = self.slots.iter().position(|slot| slot.key == *key) else { return };
        let (from, to) = (self.start(index), self.slots[index].end);
        self.text.drain(from..to);
        self.slots.remove(index);
        self.slots[index..].iter_mut().for_each(|slot| slot.end -= to - from);
    }

    fn start(&self, index: usize) -> usize {
        index.checked_sub(1).map_or(0, |before| self.slots[before].end)
    }

    fn text(&self, index: usize) -> Text<'_> {
        let slot = &self.slots[index];
        Text { whole: &self.text[self.start(index)..slot.end], names: slot.names, several: slot.several }
    }

    fn asked(&self, index: usize, question: &Question) -> bool {
        let slot = &self.slots[index];
        (question.kinds.is_empty() || question.kinds.contains(&slot.kind))
            && question.app.is_none_or(|app| slot.app.as_deref() == Some(app))
            && question.since.is_none_or(|since| slot.at.is_some_and(|at| at >= since))
            && question.until.is_none_or(|until| slot.at.is_some_and(|at| at <= until))
    }

    fn fits(&self, typed: &Typed, question: &Question) -> Fits {
        let (whole, rarest) = (Finder::new(&typed.whole), Finder::new(typed.rarest()));
        let parts: Vec<Finder> = typed.parts.iter().map(Finder::new).collect();
        let mut fits = Vec::new();
        let (mut from, mut index) = (0, 0);
        while let Some(at) = rarest.find(&self.text.as_bytes()[from..]) {
            index += self.slots[index..].partition_point(|slot| slot.end <= from + at);
            from = self.slots[index].end;
            if !self.asked(index, question) {
                continue;
            }
            let text = self.text(index);
            fits.extend(text.fit(&whole).or_else(|| text.fit_apart(&parts)).map(|fit| (fit, index)));
        }
        fits
    }

    fn slipped(&self, typed: &Typed, question: &Question) -> Fits {
        let parts: Vec<Typo> = typed.whole.split(' ').map(Typo::new).collect();
        if !parts.iter().any(Typo::may_be) {
            return Vec::new();
        }
        let near = |index: &usize| {
            let text = self.text(*index);
            let names = &text.whole[..text.names];
            parts.iter().all(|part| names.split([NEXT, ' ']).any(|word| part.near(word)))
        };
        (0..self.slots.len()).filter(|index| self.asked(*index, question)).filter(near).map(|index| (Fit::Slip, index)).collect()
    }

    fn hits(&self, fits: Fits, most: usize) -> Vec<Hit<K>> {
        let order = |a: &(Fit, usize), b: &(Fit, usize)| {
            let (one, two) = (&self.slots[a.1], &self.slots[b.1]);
            order([a.0, b.0], [one.weight, two.weight], [one.kind, two.kind], [one.at, two.at]).then(a.1.cmp(&b.1))
        };
        let mut fits = fits;
        if (1..fits.len()).contains(&most) {
            fits.select_nth_unstable_by(most - 1, order);
            fits.truncate(most);
        }
        fits.sort_unstable_by(order);
        let hit = |(fit, index): (Fit, usize)| {
            let slot = &self.slots[index];
            Hit { key: slot.key.clone(), fit, kind: slot.kind, weight: slot.weight, at: slot.at }
        };
        fits.into_iter().map(hit).collect()
    }
}

/// How well it fits, what you use most, its kind, then the newest.
fn order(fit: [Fit; 2], weight: [f32; 2], kind: [Kind; 2], at: [Option<u64>; 2]) -> Ordering {
    fit[0].cmp(&fit[1]).then(weight[1].total_cmp(&weight[0])).then(kind[0].cmp(&kind[1])).then(at[1].cmp(&at[0]))
}

/// Asks every shelf and puts the answers in one order.
pub fn ask<K: Clone + PartialEq>(shelves: &[&Shelf<K>], question: &Question) -> Vec<Hit<K>> {
    let Some(typed) = Typed::new(question.text) else { return Vec::new() };
    let every = |fits: &dyn Fn(&Shelf<K>) -> Fits| {
        shelves.iter().flat_map(|shelf| shelf.hits(fits(shelf), question.most)).collect::<Vec<_>>()
    };
    let mut hits = every(&|shelf| shelf.fits(&typed, question));
    if question.forgiving && hits.len() < FEW {
        let near = every(&|shelf| shelf.slipped(&typed, question));
        let new: Vec<_> = near.into_iter().filter(|near| hits.iter().all(|hit| hit.key != near.key)).collect();
        hits.extend(new);
    }
    hits.sort_by(|a, b| order([a.fit, b.fit], [a.weight, b.weight], [a.kind, b.kind], [a.at, b.at]));
    if question.most > 0 {
        hits.truncate(question.most);
    }
    hits
}

#[cfg(test)]
#[path = "tests/lib.rs"]
mod tests;
