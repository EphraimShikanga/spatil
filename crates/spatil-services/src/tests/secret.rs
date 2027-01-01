use super::*;

fn typed(text: &str) -> Secret {
    let mut secret = Secret::new().unwrap();
    for letter in text.chars() {
        assert!(secret.push(letter));
    }
    secret
}

#[test]
fn it_is_handed_over_as_one_line() {
    let mut out = Vec::new();
    typed("pässwörd €").hand_over(&mut out).unwrap();
    assert_eq!(out, "pässwörd €\n".as_bytes());
}

#[test]
fn the_last_letter_goes_whole_however_many_bytes_it_has() {
    let mut secret = typed("aé€😀");
    for left in [3, 2, 1, 0] {
        assert!(secret.pop());
        assert_eq!(secret.letters(), left);
    }
    assert!(!secret.pop());
    assert!(secret.is_empty());
}

#[test]
fn what_is_taken_back_is_wiped() {
    let mut secret = typed("secret");
    secret.pop();
    // SAFETY: still inside the page.
    assert_eq!(unsafe { *secret.page.as_ptr().add(5) }, 0);
    secret.clear();
    let page = unsafe { std::slice::from_raw_parts(secret.page.as_ptr(), secret.size) };
    assert!(page.iter().all(|byte| *byte == 0));
}

#[test]
fn a_letter_that_does_not_fit_is_left_out_whole() {
    let mut secret = typed(&"a".repeat(MOST_BYTES - 1));
    assert!(!secret.push('é'));
    assert!(secret.push('b'));
    assert!(!secret.push('c'));
    assert_eq!(secret.letters(), MOST_BYTES);
    let mut out = Vec::new();
    secret.hand_over(&mut out).unwrap();
    assert_eq!(out.len(), MOST_BYTES + 1);
}

#[test]
fn printing_it_says_nothing_about_it() {
    assert_eq!(format!("{:?}", typed("hunter2")), "Secret");
}

/// What the kernel says about the page: locked, left out of dumps, and not given to children.
#[test]
fn the_page_is_kept_from_swap_dumps_and_children() {
    let secret = typed("x");
    let maps = std::fs::read_to_string("/proc/self/smaps").unwrap();
    let start = format!("{:x}-", secret.page.as_ptr() as usize);
    let of_page = maps.split_once(&start).map(|(_, rest)| rest).expect("the page has an entry of its own");
    let flags = of_page.lines().find_map(|line| line.strip_prefix("VmFlags:")).unwrap();
    for flag in ["lo", "dd", "dc"] {
        assert!(flags.split_whitespace().any(|f| f == flag), "{flag} is missing from {flags}");
    }
}
