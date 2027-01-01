use std::cell::RefCell;
use std::os::unix::net::{UnixListener, UnixStream};
use std::rc::Rc;
use std::time::Duration;

use super::*;

type Answers = Rc<RefCell<Vec<(u32, Outcome)>>>;
type Told = Rc<RefCell<Vec<PasswordEvent>>>;

/// A desk whose helper is this test.
struct Table {
    desk: Desk<u32>,
    inputs: Receiver<Input>,
    listener: UnixListener,
    answers: Answers,
    told: Told,
    dir: PathBuf,
}

impl Drop for Table {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn request(id: u64) -> Request {
    let person = |uid, user: &str| Person { uid, user: user.into(), name: user.into() };
    Request { id, message: "m".into(), action: "a".into(), command: None, pid: None, people: vec![person(1000, "sam"), person(0, "root")] }
}

fn secret(text: &str) -> Secret {
    let mut secret = Secret::new().unwrap();
    text.chars().for_each(|letter| assert!(secret.push(letter)));
    secret
}

fn table(name: &str) -> Table {
    let dir = std::env::temp_dir().join(format!("spatil-desk-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let listener = UnixListener::bind(dir.join("helper")).unwrap();
    let (own, inputs) = mpsc::channel();
    let (answers, told) = (Answers::default(), Told::default());
    let (to_answers, to_told) = (answers.clone(), told.clone());
    let desk = Desk {
        helper: Some(Helper::at(&dir.join("helper"))),
        start: |command| command.spawn(),
        reply: Box::new(move |call, outcome| to_answers.borrow_mut().push((call, outcome))),
        tell: Box::new(move |event| to_told.borrow_mut().push(event)),
        own,
        waiting: VecDeque::new(),
        talk: None,
        person: 0,
        attempt: 0,
        wants: false,
        answered: false,
        closed: false,
    };
    Table { desk, inputs, listener, answers, told, dir }
}

impl Table {
    /// The helper's side of the newest talk, past its two lines of greeting, and whom it is for.
    fn helper(&self) -> (UnixStream, String) {
        use std::io::Read;
        let (mut stream, _) = self.listener.accept().unwrap();
        let mut hello = Vec::new();
        while hello.iter().filter(|byte| **byte == b'\n').count() < 2 {
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            hello.push(byte[0]);
        }
        let user = String::from_utf8(hello).unwrap().lines().next().unwrap().to_string();
        (stream, user)
    }

    fn says(&mut self, helper: &UnixStream, line: &str) {
        use std::io::Write;
        let mut helper = helper;
        helper.write_all(line.as_bytes()).unwrap();
        self.next();
    }

    fn next(&mut self) {
        match self.inputs.recv_timeout(Duration::from_secs(10)).unwrap() {
            Input::Said { attempt, line } => self.desk.said(attempt, line),
            _ => panic!("only the helper speaks here"),
        }
    }

    fn told(&self) -> Vec<PasswordEvent> {
        self.told.borrow_mut().drain(..).collect()
    }
}

#[test]
fn a_right_password_lets_the_app_through_and_the_next_one_is_asked() {
    let mut table = table("right");
    table.desk.add(1, "c1".into(), request(1));
    table.desk.add(2, "c2".into(), request(2));
    let (helper, user) = table.helper();
    assert_eq!(user, "sam");
    table.says(&helper, "PAM_PROMPT_ECHO_OFF Password: \n");
    assert_eq!(table.told(), [PasswordEvent::Asked(request(1)), PasswordEvent::Wants { id: 1, text: "Password:".into() }]);
    table.desk.answer(1, secret("x"));
    table.says(&helper, "SUCCESS\n");
    assert_eq!(*table.answers.borrow(), [(1, Outcome::Allowed)]);
    assert_eq!(table.told(), [PasswordEvent::Ended { id: 1 }, PasswordEvent::Asked(request(2))]);
}

#[test]
fn a_wrong_password_asks_again_and_the_app_hears_nothing() {
    let mut table = table("wrong");
    table.desk.add(1, "c".into(), request(1));
    let (helper, _) = table.helper();
    table.says(&helper, "PAM_PROMPT_ECHO_OFF Password: \n");
    table.desk.answer(1, secret("x"));
    table.says(&helper, "PAM_ERROR_MSG 2 attempts left\n");
    table.says(&helper, "FAILURE\n");
    let (again, _) = table.helper();
    table.says(&again, "PAM_PROMPT_ECHO_OFF Password: \n");
    assert!(table.answers.borrow().is_empty());
    let wants = PasswordEvent::Wants { id: 1, text: "Password:".into() };
    let says = PasswordEvent::Says { id: 1, text: "2 attempts left".into(), error: true };
    assert_eq!(table.told(), [PasswordEvent::Asked(request(1)), wants.clone(), says, PasswordEvent::Wrong { id: 1 }, wants]);
}

/// Without an answer from you it must not start over by itself, or a broken helper would be asked for ever.
#[test]
fn a_helper_that_fails_by_itself_waits_for_you() {
    let mut table = table("broken");
    table.desk.add(1, "c".into(), request(1));
    let (helper, _) = table.helper();
    table.says(&helper, "FAILURE\n");
    assert_eq!(table.told().last(), Some(&PasswordEvent::Broken { id: 1 }));
    table.desk.try_once();
    let (helper, _) = table.helper();
    drop(helper);
    table.next();
    assert_eq!(table.told().last(), Some(&PasswordEvent::Broken { id: 1 }));
    assert!(table.answers.borrow().is_empty());
}

#[test]
fn a_helper_that_is_not_there_is_said() {
    let mut table = table("missing");
    table.desk.helper = None;
    table.desk.add(1, "c".into(), request(1));
    assert_eq!(table.told(), [PasswordEvent::Asked(request(1)), PasswordEvent::Broken { id: 1 }]);
}

#[test]
fn an_app_that_gives_up_takes_its_card_away_or_its_place_in_the_row() {
    let mut table = table("cancel");
    for id in 1..=3 {
        table.desk.add(id as u32, format!("c{id}"), request(id));
    }
    table.desk.cancel("c2");
    table.desk.cancel("nobody");
    assert_eq!(table.told(), [PasswordEvent::Asked(request(1))]);
    table.desk.cancel("c1");
    assert_eq!(table.told(), [PasswordEvent::Ended { id: 1 }, PasswordEvent::Asked(request(3))]);
    assert_eq!(*table.answers.borrow(), [(2, Outcome::Refused), (1, Outcome::Refused)]);
}

#[test]
fn a_locked_screen_says_no_to_everybody_and_shows_nobody() {
    let mut table = table("locked");
    table.desk.add(1, "c1".into(), request(1));
    table.desk.add(2, "c2".into(), request(2));
    table.desk.closed = true;
    table.desk.refuse_all();
    table.desk.add(3, "c3".into(), request(3));
    assert_eq!(table.told(), [PasswordEvent::Asked(request(1)), PasswordEvent::Ended { id: 1 }]);
    assert_eq!(*table.answers.borrow(), [(2, Outcome::Refused), (1, Outcome::Refused), (3, Outcome::Refused)]);
}

#[test]
fn another_person_gets_a_talk_of_their_own() {
    let mut table = table("person");
    table.desk.add(1, "c".into(), request(1));
    let (first, _) = table.helper();
    table.desk.choose(1, 1);
    let (helper, user) = table.helper();
    assert_eq!(user, "root");
    table.told();
    // What the first one still says is for nobody.
    drop(first);
    table.says(&helper, "PAM_PROMPT_ECHO_OFF Password: \n");
    while table.told().is_empty() {
        table.next();
    }
    table.desk.choose(1, 9);
    assert_eq!(table.desk.person, 1);
}

/// An answer for a question that is over goes nowhere.
#[test]
fn an_answer_nobody_asked_for_is_dropped() {
    let mut table = table("stray");
    table.desk.add(1, "c".into(), request(1));
    let (helper, _) = table.helper();
    table.desk.answer(1, secret("too early"));
    table.says(&helper, "PAM_PROMPT_ECHO_OFF Password: \n");
    table.desk.answer(2, secret("somebody else's"));
    table.desk.answer(1, secret("right"));
    table.desk.answer(1, secret("twice"));
    drop(table.desk.talk.take());
    let mut heard = String::new();
    std::io::Read::read_to_string(&mut (&helper), &mut heard).unwrap();
    assert_eq!(heard, "right\n");
}

fn call(member: &str, sender: &str) -> Message {
    let builder = Message::method_call(AGENT_PATH, member).unwrap().interface(AGENT).unwrap().sender(sender.to_string()).unwrap();
    builder.build(&("cookie",)).unwrap()
}

#[test]
fn only_polkit_may_ask() {
    assert!(matches!(heard(&call("CancelAuthentication", ":1.5"), Some(":1.5")), Heard::Cancel(cookie) if cookie == "cookie"));
    assert!(matches!(heard(&call("CancelAuthentication", ":1.9"), Some(":1.5")), Heard::Stranger));
    assert!(matches!(heard(&call("BeginAuthentication", ":1.9"), Some(":1.5")), Heard::Stranger));
    assert!(matches!(heard(&call("BeginAuthentication", ":1.9"), None), Heard::Stranger));
    assert!(matches!(heard(&call("Introspect", ":1.5"), Some(":1.5")), Heard::Unknown));
}
