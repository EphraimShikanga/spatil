use super::*;

fn program(text: &str) -> (PathBuf, Option<String>) {
    toml::from_str::<X11>(text).unwrap().program(Path::new("/home/u"))
}

#[test]
fn untouched_x11_apps_open_through_the_usual_program() {
    let usual: X11 = toml::from_str("").unwrap();
    assert!(usual.enabled);
    assert_eq!(program(""), (X11_PROGRAM.into(), None));
}

#[test]
fn a_name_is_looked_up_and_a_path_is_taken_from_the_home_folder() {
    assert_eq!(program("program = \"my-satellite\"").0, PathBuf::from("my-satellite"));
    assert_eq!(program("program = \"~/bin/satellite\"").0, PathBuf::from("/home/u/bin/satellite"));
    assert_eq!(program("program = \"/opt/satellite\"").0, PathBuf::from("/opt/satellite"));
}

#[test]
fn an_empty_program_is_the_usual_one_and_says_so() {
    let (path, error) = program("program = \"  \"");
    assert_eq!(path, PathBuf::from(X11_PROGRAM));
    assert!(error.unwrap().contains("[x11] program"));
}
