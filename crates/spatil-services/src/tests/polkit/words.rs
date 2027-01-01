use super::*;

fn uid(uid: u32) -> (String, HashMap<String, OwnedValue>) {
    ("unix-user".into(), HashMap::from([("uid".into(), OwnedValue::from(uid))]))
}

fn known(uid: u32) -> Option<Person> {
    let (user, name) = match uid {
        0 => ("root", "root"),
        1000 => ("sam", "Sam"),
        1001 => ("alex", "Alex Kim"),
        _ => return None,
    };
    Some(Person { uid, user: user.into(), name: name.into() })
}

fn begin(details: &[(&str, &str)], who: Vec<(String, HashMap<String, OwnedValue>)>) -> Begin {
    let details = details.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    ("org.example.install".into(), "Install\n  a program".into(), "icon".into(), details, "cookie".into(), who)
}

#[test]
fn every_kind_of_line_is_read() {
    assert_eq!(Line::read("PAM_PROMPT_ECHO_OFF Password: "), Some(Line::Asks("Password:".into())));
    assert_eq!(Line::read("PAM_PROMPT_ECHO_ON Code: "), Some(Line::Asks("Code:".into())));
    assert_eq!(Line::read("PAM_ERROR_MSG 2 attempts left"), Some(Line::Error("2 attempts left".into())));
    assert_eq!(Line::read("PAM_TEXT_INFO Place your finger"), Some(Line::Info("Place your finger".into())));
    assert_eq!(Line::read("SUCCESS"), Some(Line::Right));
    assert_eq!(Line::read("FAILURE"), Some(Line::Wrong));
    assert_eq!(Line::read("SUCCESSFUL"), None);
    assert_eq!(Line::read(""), None);
}

#[test]
fn escaped_text_is_read_back() {
    assert_eq!(unescape(r#"a\nb\t\"c\" \\"#), "a\nb\t\"c\" \\");
    assert_eq!(unescape(r"Passwort f\303\274r"), "Passwort für");
    assert_eq!(unescape(r"\7x\"), "\u{7}x");
    assert_eq!(Line::read(r"PAM_TEXT_INFO one\ntwo"), Some(Line::Info("one two".into())));
}

#[test]
fn you_come_first_and_groups_are_left_out() {
    let group = ("unix-group".to_string(), HashMap::from([("gid".to_string(), OwnedValue::from(10u32))]));
    let (request, cookie) = request(7, begin(&[], vec![uid(0), group, uid(1001), uid(1000), uid(1000), uid(4242)]), 1000, known).unwrap();
    assert_eq!(request.people.iter().map(|p| p.user.as_str()).collect::<Vec<_>>(), ["sam", "root", "alex"]);
    assert_eq!((request.id, cookie.as_str(), request.message.as_str()), (7, "cookie", "Install a program"));
}

#[test]
fn nobody_known_means_no_request() {
    assert!(request(1, begin(&[], vec![uid(4242)]), 1000, known).is_none());
    assert!(request(1, begin(&[], vec![]), 1000, known).is_none());
}

#[test]
fn the_details_name_the_command_and_the_program() {
    let about = [("polkit.subject-pid", "812"), ("command_line", "/usr/bin/ls -l"), ("program", "/usr/bin/ls")];
    let (found, _) = request(1, begin(&about, vec![uid(1000)]), 1000, known).unwrap();
    assert_eq!((found.pid, found.command.as_deref()), (Some(812), Some("/usr/bin/ls -l")));
    let (found, _) = request(1, begin(&[("polkit.subject-pid", "x"), ("command_line", " ")], vec![uid(1000)]), 1000, known).unwrap();
    assert_eq!((found.pid, found.command), (None, None));
}

#[test]
fn a_person_is_called_by_their_full_name_if_they_gave_one() {
    assert_eq!(called("sam", "Sam Lee,,,"), "Sam Lee");
    assert_eq!(called("sam", ""), "sam");
    assert_eq!(called("sam", ",room 4"), "sam");
    assert_eq!(person(0).map(|root| root.user).as_deref(), Some("root"));
}
