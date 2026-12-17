use super::*;

#[test]
fn the_ring_keeps_the_newest_lines() {
    let mut ring = Ring::new(3);
    for i in 0..5 {
        ring.push(&format!("line {i}"));
    }
    assert_eq!(ring.text(), "line 2\nline 3\nline 4\n");
}

#[test]
fn an_empty_ring_is_empty_text() {
    assert_eq!(Ring::new(3).text(), "");
}
