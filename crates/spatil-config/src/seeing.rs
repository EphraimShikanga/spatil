//! How large and how clear what Spatil draws is, and the magnifier.

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Seeing {
    /// Everything Spatil draws, times this, on top of a monitor's own scale.
    pub size: f32,
    /// "normal" or "more".
    pub contrast: String,
    /// How much larger the magnifier's picture gets with one press.
    pub magnifier_step: f32,
    /// "always", or "edge": only when the pointer comes to the edge of the picture.
    pub magnifier_follows: String,
    /// The picture also goes to where you type.
    pub magnifier_typing: bool,
}

impl Default for Seeing {
    fn default() -> Self {
        Self { size: 1.0, contrast: "normal".into(), magnifier_step: 1.25, magnifier_follows: "always".into(), magnifier_typing: true }
    }
}

impl Seeing {
    const SIZES: [f32; 2] = [1.0, 2.0];
    const STEPS: [f32; 2] = [1.1, 2.0];

    pub fn more_contrast(&self) -> bool {
        self.contrast.eq_ignore_ascii_case("more")
    }

    pub fn follows_at_the_edge(&self) -> bool {
        self.magnifier_follows.eq_ignore_ascii_case("edge")
    }

    /// Back to the usual what is none of its choices or out of its range; says what was wrong.
    pub(crate) fn check(&mut self) -> Vec<String> {
        let usual = Self::default();
        let mut wrong = Vec::new();
        for (name, value, [low, high], usual) in
            [("size", &mut self.size, Self::SIZES, usual.size), ("magnifier_step", &mut self.magnifier_step, Self::STEPS, usual.magnifier_step)]
        {
            if !(low..=high).contains(value) {
                wrong.push(format!("[seeing] {name} = {value}: expected a number from {low} to {high}; using {usual}"));
                *value = usual;
            }
        }
        for (name, value, choices) in
            [("contrast", &mut self.contrast, ["normal", "more"]), ("magnifier_follows", &mut self.magnifier_follows, ["always", "edge"])]
        {
            if !choices.iter().any(|choice| value.eq_ignore_ascii_case(choice)) {
                let [usual, other] = choices;
                wrong.push(format!("[seeing] {name} = {value:?}: expected {usual:?} or {other:?}; using {usual:?}"));
                *value = usual.into();
            }
        }
        wrong
    }
}

#[cfg(test)]
#[path = "tests/seeing.rs"]
mod tests;
