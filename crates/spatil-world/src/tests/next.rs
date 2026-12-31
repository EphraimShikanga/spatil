use super::Next;

#[test]
fn the_sooner_wins() {
    let rest: Next<u32> = Next::Rest;
    assert_eq!(rest.or(Next::Rest), Next::Rest);
    assert_eq!(rest.or(Next::At(5)), Next::At(5));
    assert_eq!(Next::At(5).or(Next::At(3)), Next::At(3));
    assert_eq!(Next::At(3).or(Next::At(5)), Next::At(3));
    assert_eq!(Next::At(3).or(Next::Now), Next::Now);
    assert_eq!(Next::Now.or(rest), Next::Now);
}

#[test]
fn a_moment_is_told_on_another_clock() {
    assert_eq!(Next::At(2).map(|s| s * 1000), Next::At(2000));
    assert_eq!(Next::<u32>::Now.map(|s| s * 1000), Next::Now);
    assert_eq!(Next::<u32>::at(None), Next::Rest);
}
