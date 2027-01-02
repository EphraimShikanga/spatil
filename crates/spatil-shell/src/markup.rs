//! A notification body's runs, wrapped and cut to fit its card.

use spatil_hud::canvas::Run;
use spatil_hud::size::text;

const BODY_SIZE: f32 = text::SMALL;
const BODY_WIDTH: f32 = 282.0;
const BODY_LINES: usize = 2;

#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
}

/// The spans with the first `chars` characters kept, an ellipsis appended when cut.
fn truncate(spans: &[Span], chars: usize) -> Vec<Span> {
    let mut left = chars;
    let mut out: Vec<Span> = Vec::new();
    for span in spans {
        if left == 0 {
            break;
        }
        let text: String = span.text.chars().take(left).collect();
        left -= text.chars().count();
        out.push(Span { text, ..span.clone() });
    }
    while let Some(last) = out.last_mut() {
        let trimmed = last.text.trim_end().len();
        last.text.truncate(trimmed);
        if !last.text.is_empty() {
            last.text.push('…');
            break;
        }
        out.pop();
    }
    out
}

pub fn markup_runs(spans: &[Span], color: [f32; 4]) -> Vec<Run> {
    spans
        .iter()
        .map(|s| {
            let weight = if s.bold { 700 } else { 400 };
            Run::text(s.text.clone(), if s.italic { weight | spatil_hud::text::ITALIC } else { weight }, color)
        })
        .collect()
}

fn lines(spans: &[Span], font: &str) -> usize {
    spatil_hud::canvas::layout_flow(&markup_runs(spans, [1.0; 4]), font, BODY_SIZE, BODY_WIDTH).last().map_or(0, |f| f.line + 1)
}

/// At most two lines, cut with an ellipsis at the longest prefix that still fits.
pub fn fit_body(spans: &[Span], font: &str) -> Vec<Span> {
    let flat: Vec<Span> = spans.iter().map(|s| Span { text: s.text.replace(['\n', '\t'], " "), ..s.clone() }).collect();
    if lines(&flat, font) <= BODY_LINES {
        return flat;
    }
    let total: usize = flat.iter().map(|s| s.text.chars().count()).sum();
    let (mut lo, mut hi) = (0, total);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if lines(&truncate(&flat, mid), font) <= BODY_LINES {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    truncate(&flat, lo)
}

#[cfg(test)]
#[path = "tests/markup.rs"]
mod tests;
