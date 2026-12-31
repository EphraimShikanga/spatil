//! When something has to be drawn again.

/// The answer of everything that is drawn: `T` is a moment on the clock of whoever asks.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Next<T> {
    /// Not before something happens to it.
    #[default]
    Rest,
    /// By itself, then.
    At(T),
    /// It is moving.
    Now,
}

impl<T: PartialOrd> Next<T> {
    pub fn moving(moves: bool) -> Self {
        if moves { Self::Now } else { Self::Rest }
    }

    pub fn at(moment: Option<T>) -> Self {
        moment.map_or(Self::Rest, Self::At)
    }

    /// The sooner of the two.
    pub fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Now, _) | (_, Self::Now) => Self::Now,
            (Self::At(a), Self::At(b)) => Self::At(if b < a { b } else { a }),
            (Self::Rest, next) | (next, Self::Rest) => next,
        }
    }

    pub fn map<U>(self, to: impl FnOnce(T) -> U) -> Next<U> {
        match self {
            Self::Rest => Next::Rest,
            Self::At(moment) => Next::At(to(moment)),
            Self::Now => Next::Now,
        }
    }
}

#[cfg(test)]
#[path = "tests/next.rs"]
mod tests;
