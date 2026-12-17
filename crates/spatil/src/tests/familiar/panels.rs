use super::*;

#[test]
fn sections_stack_from_the_far_edge_or_beside_the_orb() {
    let s = [("head", 40.0), ("body", 100.0), ("foot", 56.0)];
    assert_eq!(height(&[40.0, 100.0, 56.0], 12.0), 24.0 + 196.0 + 24.0);
    let b = place(Corner::BottomRight, [0.0, 100.0, 380.0, 244.0], &s, "foot", 12.0);
    assert_eq!(b.iter().map(|(n, y, _)| (*n, *y)).collect::<Vec<_>>(), vec![("head", 112.0), ("body", 164.0), ("foot", 276.0)]);
    let t = place(Corner::TopLeft, [0.0, 12.0, 380.0, 244.0], &s, "foot", 12.0);
    assert_eq!(t[0], ("foot", 24.0, 56.0), "the Foot's orb is the closed orb");
    assert_eq!(t[1].0, "head", "the head stays beside the Foot");
}
