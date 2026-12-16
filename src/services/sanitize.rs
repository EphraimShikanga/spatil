pub const MAX_LABEL_CHARS: usize = 256;

/// Flattens an externally-supplied string to one printable line of bounded length.
pub fn sanitize(input: &str) -> String {
    sanitize_to(input, MAX_LABEL_CHARS)
}

pub fn sanitize_to(input: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    let mut pending_space = false;
    for ch in input.chars() {
        if count >= max_chars {
            break;
        }
        if ch.is_whitespace() || ch == '\u{2028}' || ch == '\u{2029}' {
            pending_space = !out.is_empty();
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if pending_space {
            out.push(' ');
            count += 1;
            pending_space = false;
            if count >= max_chars {
                break;
            }
        }
        out.push(ch);
        count += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_control_characters_and_collapses_whitespace() {
        assert_eq!(sanitize("Wi\u{0000}Fi"), "WiFi");
        assert_eq!(sanitize("a\nb\tc"), "a b c");
        assert_eq!(sanitize("  padded  "), "padded");
        assert_eq!(sanitize(""), "");
    }

    #[test]
    fn sanitize_clamps_length() {
        let long = "x".repeat(MAX_LABEL_CHARS * 4);
        assert_eq!(sanitize(&long).chars().count(), MAX_LABEL_CHARS);
    }

    #[test]
    fn sanitize_keeps_non_latin_text() {
        assert_eq!(sanitize("日本語"), "日本語");
        assert_eq!(sanitize("العربية"), "العربية");
    }
}
