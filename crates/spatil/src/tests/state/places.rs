use super::*;

#[test]
fn the_shipped_distances_are_the_rules_own() {
    assert_eq!(distances(&Workspaces::default()), Distances::default());
}
