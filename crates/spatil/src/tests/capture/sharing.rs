use super::*;

fn lines(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| line.to_string()).collect()
}

#[test]
fn a_window_is_found_by_its_identifier_whatever_its_title() {
    let given = lines(&["Monitor: DP-1 HP E243m", "Window: notes (draft) (abc123)", "Window: (abc123) (def456)"]);
    assert_eq!(line_for(&given, false, "abc123").as_deref(), Some("Window: notes (draft) (abc123)"));
    assert_eq!(line_for(&given, false, "def456").as_deref(), Some("Window: (abc123) (def456)"));
    assert_eq!(line_for(&given, false, "draft"), None);
}

#[test]
fn a_screen_is_found_by_its_whole_name() {
    let given = lines(&["Monitor: DP-11 one", "Monitor: DP-1 two"]);
    assert_eq!(line_for(&given, true, "DP-1").as_deref(), Some("Monitor: DP-1 two"));
    assert_eq!(line_for(&given, true, "DP-2"), None, "the app didn't ask for it");
    assert_eq!(line_for(&lines(&["Window: Monitor: DP-1 (x)"]), true, "DP-1"), None, "a title says nothing about screens");
}

#[test]
fn with_no_lines_the_answer_is_the_plain_one() {
    assert_eq!(line_for(&[], true, "DP-1").as_deref(), Some("Monitor: DP-1"));
    assert_eq!(line_for(&[], false, "abc").as_deref(), Some("Window: abc"));
}

#[test]
fn a_picture_is_halved_until_the_next_half_would_be_too_small() {
    assert_eq!(halvings((1920, 1080), (200, 108)), 3);
    assert_eq!(halvings((200, 108), (200, 108)), 0);
    assert_eq!(halvings((100, 50), (200, 108)), 0);
    assert_eq!(halvings((200, 4000), (200, 100)), 5, "a tall window has to be small enough both ways");
}
