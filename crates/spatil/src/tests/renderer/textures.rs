use super::*;

#[test]
fn small_pictures_wait_until_there_are_many() {
    let mut unsent = Unsent::default();
    assert!((1..UNSENT_PICTURES).all(|_| !unsent.add(4)));
    assert!(unsent.add(4));
}

#[test]
fn large_pictures_wait_until_they_are_heavy() {
    let screen = 1920 * 1080 * 4;
    let mut unsent = Unsent::default();
    assert_eq!((1..).find(|_| unsent.add(screen)), Some(2));
}
