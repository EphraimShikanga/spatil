use super::*;

#[test]
fn later_scalar_wins_and_tables_merge() {
    let mut base: Table = toml::from_str("a = 1\n[t]\nx = 1\ny = 1\n").unwrap();
    let over: Table = toml::from_str("a = 2\n[t]\ny = 9\nz = 9\n").unwrap();
    merge_tables(&mut base, over);
    assert_eq!(base["a"].as_integer(), Some(2));
    let t = base["t"].as_table().unwrap();
    assert_eq!(t["x"].as_integer(), Some(1));
    assert_eq!(t["y"].as_integer(), Some(9));
    assert_eq!(t["z"].as_integer(), Some(9));
}

#[test]
fn arrays_are_replaced_not_concatenated() {
    let mut base: Table = toml::from_str("v = [1, 2]\n").unwrap();
    let over: Table = toml::from_str("v = [3]\n").unwrap();
    merge_tables(&mut base, over);
    assert_eq!(base["v"].as_array().unwrap().len(), 1);
}
