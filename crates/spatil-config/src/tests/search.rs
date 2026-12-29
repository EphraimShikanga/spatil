use super::*;

fn read(text: &str) -> (SpatilConfig, Vec<String>) {
    let mut config: SpatilConfig = toml::from_str(text).unwrap();
    let errors = check(&mut config);
    (config, errors)
}

#[test]
fn everything_is_found_unless_the_list_says_otherwise() {
    let (usual, errors) = read("");
    assert!(FINDS.iter().all(|name| usual.search.finds(name)) && errors.is_empty());
    let (some, errors) = read("[search]\nfinds = [\"Apps\", \" panels\"]\n");
    assert!(some.search.finds("apps") && some.search.finds("panels") && !some.search.finds("windows") && errors.is_empty());
    let (none, errors) = read("[search]\nfinds = []\n");
    assert!(none.search.finds.is_empty() && errors.is_empty());
}

#[test]
fn a_word_it_doesnt_know_is_named_and_left_out() {
    let (config, errors) = read("[search]\nfinds = [\"apps\", \"files\"]\n");
    assert_eq!(config.search.finds, ["apps"]);
    assert!(errors.len() == 1 && errors[0].contains("\"files\""), "{errors:?}");
}
