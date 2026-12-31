use super::*;

#[test]
fn a_program_is_usable_if_it_says_so() {
    assert_eq!(can_be_used(Path::new("true"), ":63"), Ok(()));
    assert_eq!(can_be_used(Path::new("false"), ":63"), Err(NoX11::TooOld));
    assert_eq!(can_be_used(Path::new("/nowhere/at/all"), ":63"), Err(NoX11::Missing));
}

#[test]
fn one_that_never_answers_is_not_waited_for() {
    let mut child = Command::new("sleep").arg("30").stdout(Stdio::piped()).spawn().unwrap();
    assert_eq!(read_within(child.stdout.take().unwrap().into(), Duration::from_millis(50)), None);
    child.kill().unwrap();
    child.wait().unwrap();
}
