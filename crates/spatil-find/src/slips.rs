//! Typing mistakes: whether a word is a slip or two away from the start of another.

/// Shorter than this, a slip away is another word altogether.
const LEAST: usize = 4;
/// From this length on, two slips are forgiven.
const LONG: usize = 8;
/// Longer words are not compared.
const MOST: usize = 32;
const SLIPS: usize = 2;

/// A typed word that may have a mistake in it.
pub(crate) struct Typo<'a> {
    text: &'a str,
    letters: Vec<char>,
    /// How many slips are forgiven.
    slips: usize,
}

impl<'a> Typo<'a> {
    pub fn new(text: &'a str) -> Self {
        let letters: Vec<char> = text.chars().collect();
        let slips = match letters.len() {
            LEAST..LONG => 1,
            LONG..=MOST => SLIPS,
            _ => 0,
        };
        Self { text, letters, slips }
    }

    pub fn may_be(&self) -> bool {
        self.slips > 0
    }

    /// Whether it is near enough to the start of `word`: a letter missing, added, wrong or
    /// swapped with the next. One that may have no slip has to be right.
    pub fn near(&self, word: &str) -> bool {
        if !self.may_be() {
            return word.starts_with(self.text);
        }
        let mut start = ['\0'; MOST + SLIPS];
        let mut length = 0;
        for (place, letter) in start[..self.letters.len() + self.slips].iter_mut().zip(word.chars()) {
            *place = letter;
            length += 1;
        }
        length + self.slips >= self.letters.len() && self.distance(&start[..length]) <= self.slips
    }

    /// The fewest slips to any start of `word`; more than are forgiven is only that.
    fn distance(&self, word: &[char]) -> usize {
        let typed = &self.letters;
        let n = typed.len();
        let mut rows = [[0u8; MOST + 1]; 3];
        (0..=n).for_each(|j| rows[0][j] = j as u8);
        let mut best = n as u8;
        for i in 1..=word.len() {
            let (two, one, now) = ((i + 1) % 3, (i - 1) % 3, i % 3);
            rows[now][0] = i as u8;
            let mut nearest = i as u8;
            for j in 1..=n {
                let wrong = rows[one][j - 1] + (word[i - 1] != typed[j - 1]) as u8;
                let mut least = wrong.min(rows[one][j] + 1).min(rows[now][j - 1] + 1);
                if i > 1 && j > 1 && word[i - 1] == typed[j - 2] && word[i - 2] == typed[j - 1] {
                    least = least.min(rows[two][j - 2] + 1);
                }
                rows[now][j] = least;
                nearest = nearest.min(least);
            }
            best = best.min(rows[now][n]);
            if nearest as usize > self.slips {
                break;
            }
        }
        best as usize
    }
}

#[cfg(test)]
#[path = "tests/slips.rs"]
mod tests;
