use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::sync::mpsc;
use std::time::Duration;

use super::*;

const WAIT: Duration = Duration::from_secs(10);

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("spatil-helper-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn secret(text: &str) -> Secret {
    let mut secret = Secret::new().unwrap();
    text.chars().for_each(|letter| assert!(secret.push(letter)));
    secret
}

fn plainly(command: &mut Command) -> io::Result<Child> {
    command.spawn()
}

#[test]
fn the_socket_hears_the_user_the_cookie_and_the_answer() {
    let dir = folder("socket");
    let listener = UnixListener::bind(dir.join("helper")).unwrap();
    let helper = Helper::at(&dir.join("helper"));
    assert!(matches!(helper, Helper::Socket(_)));
    let other = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let mut next = || lines.next().unwrap().unwrap();
        let hello = (next(), next());
        (&stream).write_all(b"PAM_PROMPT_ECHO_OFF Password: \n").unwrap();
        let answer = next();
        (&stream).write_all(b"SUCCESS\n").unwrap();
        (hello.0, hello.1, answer)
    });
    let (to, from) = mpsc::channel();
    let mut talk = Talk::start(&helper, plainly, "sam", "1-abc", move |line| drop(to.send(line))).unwrap();
    assert_eq!(from.recv_timeout(WAIT).unwrap(), Some(Line::Asks("Password:".into())));
    talk.answer(secret("not a real one")).unwrap();
    assert_eq!(from.recv_timeout(WAIT).unwrap(), Some(Line::Right));
    assert_eq!(other.join().unwrap(), ("sam".into(), "1-abc".into(), "not a real one".into()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_program_is_told_the_user_on_its_command_line() {
    let dir = folder("program");
    let path = dir.join("helper");
    std::fs::write(&path, "#!/bin/sh\nread cookie\necho \"PAM_TEXT_INFO $1 $cookie\"\necho 'PAM_PROMPT_ECHO_OFF Password: '\nread answer\n[ \"$answer\" = right ] && echo SUCCESS || echo FAILURE\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    for (answer, verdict) in [("right", Line::Right), ("else", Line::Wrong)] {
        let (to, from) = mpsc::channel();
        let mut talk = Talk::start(&Helper::at(&path), plainly, "sam", "2-def", move |line| drop(to.send(line))).unwrap();
        assert_eq!(from.recv_timeout(WAIT).unwrap(), Some(Line::Info("sam 2-def".into())));
        assert_eq!(from.recv_timeout(WAIT).unwrap(), Some(Line::Asks("Password:".into())));
        talk.answer(secret(answer)).unwrap();
        assert_eq!(from.recv_timeout(WAIT).unwrap(), Some(verdict));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dropping_the_talk_ends_the_program() {
    let dir = folder("dropped");
    let path = dir.join("helper");
    std::fs::write(&path, "#!/bin/sh\necho 'PAM_TEXT_INFO here'\nexec sleep 60\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (to, from) = mpsc::channel();
    let talk = Talk::start(&Helper::at(&path), plainly, "sam", "c", move |line| drop(to.send(line))).unwrap();
    assert_eq!(from.recv_timeout(WAIT).unwrap(), Some(Line::Info("here".into())));
    drop(talk);
    assert_eq!(from.recv_timeout(WAIT).unwrap(), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn words_nobody_knows_end_it() {
    let heard = |text: &str| {
        let mut out = Vec::new();
        listen(text.as_bytes(), |line| out.push(line));
        out
    };
    assert_eq!(heard("hello\nSUCCESS\n"), [None]);
    assert_eq!(heard("PAM_TEXT_INFO a\n"), [Some(Line::Info("a".into())), None]);
    assert_eq!(heard("SUCCESS"), [None], "half a line is no yes");
    assert_eq!(heard("FAILURE\nSUCCESS\n"), [Some(Line::Wrong)]);
}
