//! Finding an app by what was typed: how well a name fits, whatever its capitals and accents.

/// Lower case, without accents, and with one space between words.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            c if c.is_whitespace() => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            '\u{300}'..='\u{36f}' => {}
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'ǎ' => out.push('a'),
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => out.push('c'),
            'ď' | 'đ' | 'ð' => out.push('d'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => out.push('e'),
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => out.push('g'),
            'ĥ' | 'ħ' => out.push('h'),
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ǐ' => out.push('i'),
            'ĵ' => out.push('j'),
            'ķ' => out.push('k'),
            'ĺ' | 'ļ' | 'ľ' | 'ł' => out.push('l'),
            'ñ' | 'ń' | 'ņ' | 'ň' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ǒ' => out.push('o'),
            'ŕ' | 'ŗ' | 'ř' => out.push('r'),
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => out.push('s'),
            'ţ' | 'ť' | 'ț' | 'ŧ' => out.push('t'),
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ǔ' => out.push('u'),
            'ŵ' => out.push('w'),
            'ý' | 'ÿ' | 'ŷ' => out.push('y'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            'þ' => out.push_str("th"),
            c => out.push(c),
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// What an app can be found by, folded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Words {
    name: String,
    /// What kind of app it is, and its own keywords.
    others: Vec<String>,
}

impl Words {
    pub fn new<'a>(name: &str, others: impl IntoIterator<Item = &'a str>) -> Self {
        Self { name: fold(name), others: others.into_iter().map(fold).collect() }
    }

    /// How well it fits `typed`, which is folded; the best is 0. None if it doesn't.
    fn rank(&self, typed: &str) -> Option<u8> {
        if self.name.starts_with(typed) {
            Some(0)
        } else if a_word_starts(&self.name, typed) {
            Some(1)
        } else if self.name.contains(typed) {
            Some(2)
        } else {
            self.others.iter().any(|other| a_word_starts(other, typed)).then_some(3)
        }
    }
}

/// Whether `typed` stands at the start of a word of `text`.
fn a_word_starts(text: &str, typed: &str) -> bool {
    text.match_indices(typed).any(|(at, _)| !text[..at].ends_with(char::is_alphanumeric))
}

/// The places in `all` of what fits `typed`, the best first, else in the order they are in.
pub fn find<'a>(typed: &str, all: impl IntoIterator<Item = &'a Words>) -> Vec<usize> {
    let typed = fold(typed);
    if typed.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(u8, usize)> = all.into_iter().enumerate().filter_map(|(i, words)| Some((words.rank(&typed)?, i))).collect();
    hits.sort();
    hits.into_iter().map(|(_, i)| i).collect()
}

#[cfg(test)]
#[path = "tests/find.rs"]
mod tests;
