//! Spatil as polkit's authentication agent: it asks for the password when an app needs admin rights.

pub mod helper;
pub mod words;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

use futures_util::stream::{self, StreamExt};
use zbus::message::Type as MessageType;
use zbus::zvariant::Value;
use zbus::{Connection, MatchRule, Message, MessageStream};

use crate::secret::Secret;
use helper::{Helper, Start, Talk};
use words::Line;
pub use words::{Person, Request};

const SERVICE: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY: &str = "org.freedesktop.PolicyKit1.Authority";
const AGENT_PATH: &str = "/spatil/passwords";
const AGENT: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";
const CANCELLED: &str = "org.freedesktop.PolicyKit1.Error.Cancelled";
/// The helper reads no longer one.
const LONGEST_COOKIE: usize = 4096;
/// More would be a program gone wrong, not things to ask a person.
const MOST_WAITING: usize = 16;

pub struct Config {
    /// A stand-in for polkit's helper, for tests.
    pub helper: Option<PathBuf>,
    pub start: Start,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordEvent {
    /// The next one to ask about. Nothing else is asked until `Ended`.
    Asked(Request),
    /// The system waits for one line of text.
    Wants { id: u64, text: String },
    Says { id: u64, text: String, error: bool },
    /// The password wasn't right. It asks again by itself.
    Wrong { id: u64 },
    /// It said no without an answer from you, or couldn't be asked. `again` starts it once more.
    Broken { id: u64 },
    Ended { id: u64 },
}

impl PasswordEvent {
    /// The question it is about.
    pub fn id(&self) -> u64 {
        match self {
            Self::Asked(request) => request.id,
            Self::Wants { id, .. } | Self::Says { id, .. } | Self::Wrong { id } | Self::Broken { id } | Self::Ended { id } => *id,
        }
    }
}

enum Input {
    Bus(Message),
    Said { attempt: u64, line: Option<Line> },
    Answer { id: u64, secret: Secret },
    Person { id: u64, index: usize },
    Again { id: u64 },
    Refuse { id: u64 },
    Closed(bool),
    Stop,
}

/// Dropping it takes Spatil off polkit's list, and everybody who waits gets a no.
pub struct PasswordAgent {
    to: Sender<Input>,
}

impl PasswordAgent {
    pub fn answer(&self, id: u64, secret: Secret) {
        let _ = self.to.send(Input::Answer { id, secret });
    }

    /// Asks for another person's password instead: an index in the request's `people`.
    pub fn person(&self, id: u64, index: usize) {
        let _ = self.to.send(Input::Person { id, index });
    }

    pub fn again(&self, id: u64) {
        let _ = self.to.send(Input::Again { id });
    }

    pub fn refuse(&self, id: u64) {
        let _ = self.to.send(Input::Refuse { id });
    }

    /// While the screen is locked everybody gets a no.
    pub fn closed(&self, closed: bool) {
        let _ = self.to.send(Input::Closed(closed));
    }
}

impl Drop for PasswordAgent {
    fn drop(&mut self) {
        let _ = self.to.send(Input::Stop);
    }
}

pub fn spawn(config: Config, events: calloop::channel::Sender<PasswordEvent>) -> Option<PasswordAgent> {
    let (to, inputs) = mpsc::channel();
    let own = to.clone();
    std::thread::Builder::new()
        .name("spatil-polkit".into())
        .spawn(move || run(config, events, own, inputs))
        .map_err(|err| tracing::warn!("passwords: could not start the thread: {err}"))
        .ok()?;
    Some(PasswordAgent { to })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Allowed,
    Refused,
}

/// One app that waits. `call` is what it gets its answer by.
struct Waiting<C> {
    call: C,
    cookie: String,
    request: Request,
}

/// Everybody who waits, one of them being asked about: the front one.
struct Desk<C> {
    helper: Option<Helper>,
    start: Start,
    reply: Box<dyn FnMut(C, Outcome)>,
    tell: Box<dyn FnMut(PasswordEvent)>,
    own: Sender<Input>,
    waiting: VecDeque<Waiting<C>>,
    talk: Option<Talk>,
    person: usize,
    /// Which talk a line belongs to: the last words of one that was ended still arrive.
    attempt: u64,
    wants: bool,
    answered: bool,
    closed: bool,
}

impl<C> Desk<C> {
    fn add(&mut self, call: C, cookie: String, request: Request) {
        if self.closed || self.waiting.len() == MOST_WAITING {
            tracing::info!("passwords: refused {}: {}", request.action, if self.closed { "the screen is locked" } else { "too many wait" });
            return (self.reply)(call, Outcome::Refused);
        }
        tracing::info!("passwords: {} is asked for by process {:?}", request.action, request.pid);
        self.waiting.push_back(Waiting { call, cookie, request });
        if self.waiting.len() == 1 {
            self.ask();
        }
    }

    fn ask(&mut self) {
        let Some(first) = self.waiting.front() else { return };
        self.person = 0;
        (self.tell)(PasswordEvent::Asked(first.request.clone()));
        self.try_once();
    }

    fn is_asked(&self, id: u64) -> bool {
        self.waiting.front().is_some_and(|first| first.request.id == id)
    }

    fn try_once(&mut self) {
        self.talk = None;
        self.attempt += 1;
        (self.wants, self.answered) = (false, false);
        let Some(first) = self.waiting.front() else { return };
        let Some(person) = first.request.people.get(self.person) else { return };
        let (own, attempt) = (self.own.clone(), self.attempt);
        let said = move |line| drop(own.send(Input::Said { attempt, line }));
        let started = match &self.helper {
            Some(helper) => Talk::start(helper, self.start, &person.user, &first.cookie, said),
            None => Err(std::io::ErrorKind::NotFound.into()),
        };
        match started {
            Ok(talk) => self.talk = Some(talk),
            Err(err) => {
                tracing::warn!("passwords: polkit's helper could not be reached: {err}");
                let id = first.request.id;
                (self.tell)(PasswordEvent::Broken { id });
            }
        }
    }

    fn said(&mut self, attempt: u64, line: Option<Line>) {
        if attempt != self.attempt || self.talk.is_none() {
            return;
        }
        let Some(id) = self.waiting.front().map(|first| first.request.id) else { return };
        match line {
            Some(Line::Asks(text)) => {
                self.wants = true;
                (self.tell)(PasswordEvent::Wants { id, text });
            }
            Some(Line::Error(text)) => (self.tell)(PasswordEvent::Says { id, text, error: true }),
            Some(Line::Info(text)) => (self.tell)(PasswordEvent::Says { id, text, error: false }),
            Some(Line::Right) => self.finish(Outcome::Allowed),
            Some(Line::Wrong) if self.answered => {
                (self.tell)(PasswordEvent::Wrong { id });
                self.try_once();
            }
            Some(Line::Wrong) | None => {
                self.talk = None;
                (self.tell)(PasswordEvent::Broken { id });
            }
        }
    }

    fn answer(&mut self, id: u64, secret: Secret) {
        // Nobody may hear an answer that was meant for another question.
        if !self.is_asked(id) || !std::mem::take(&mut self.wants) {
            return;
        }
        let Some(talk) = self.talk.as_mut() else { return };
        self.answered = true;
        if let Err(err) = talk.answer(secret) {
            tracing::warn!("passwords: polkit's helper took no answer: {err}");
        }
    }

    fn choose(&mut self, id: u64, index: usize) {
        let known = self.waiting.front().is_some_and(|first| first.request.people.len() > index);
        if self.is_asked(id) && known && self.person != index {
            self.person = index;
            self.try_once();
        }
    }

    fn finish(&mut self, outcome: Outcome) {
        self.talk = None;
        let Some(first) = self.waiting.pop_front() else { return };
        tracing::info!("passwords: {} was {}", first.request.action, if outcome == Outcome::Allowed { "allowed" } else { "refused" });
        (self.reply)(first.call, outcome);
        (self.tell)(PasswordEvent::Ended { id: first.request.id });
        self.ask();
    }

    /// The app gave up.
    fn cancel(&mut self, cookie: &str) {
        match self.waiting.iter().position(|one| one.cookie == cookie) {
            Some(0) => self.finish(Outcome::Refused),
            Some(at) => {
                if let Some(one) = self.waiting.remove(at) {
                    (self.reply)(one.call, Outcome::Refused);
                }
            }
            None => {}
        }
    }

    fn refuse_all(&mut self) {
        // The others first, so that none of them is asked about for a moment.
        for one in self.waiting.split_off(self.waiting.len().min(1)) {
            (self.reply)(one.call, Outcome::Refused);
        }
        self.finish(Outcome::Refused);
    }
}

fn run(config: Config, events: calloop::channel::Sender<PasswordEvent>, own: Sender<Input>, inputs: Receiver<Input>) {
    let connection = match pollster::block_on(Connection::system()) {
        Ok(connection) => connection,
        Err(err) => return tracing::info!("passwords: no system bus ({err}); apps can't ask for one"),
    };
    let env = std::env::var("XDG_SESSION_ID").ok();
    // A helper that was named is a stand-in, where no login session has to be.
    let stand_in = config.helper.as_ref().map(|_| "test".to_string());
    let Some(session) = pollster::block_on(crate::logind::session_of_this(&connection, env.as_deref())).or(stand_in) else {
        return tracing::info!("passwords: no login session; apps can't ask for one");
    };
    if !listen(&connection, own.clone()) {
        return;
    }
    // After listening began, so that nothing in between is missed. polkit starts when it is first spoken to.
    register(&connection, &session);
    let mut polkit = pollster::block_on(owner(&connection));

    let replies = connection.clone();
    let mut desk = Desk {
        helper: config.helper.as_deref().map(Helper::at).or_else(Helper::find),
        start: config.start,
        reply: Box::new(move |call: Message, outcome| reply(&replies, &call, outcome)),
        tell: Box::new(move |event| drop(events.send(event))),
        own,
        waiting: VecDeque::new(),
        talk: None,
        person: 0,
        attempt: 0,
        wants: false,
        answered: false,
        closed: false,
    };
    // SAFETY: asks for one number.
    let me = unsafe { libc::getuid() };
    let mut next = 0;
    while let Ok(input) = inputs.recv() {
        match input {
            Input::Bus(message) => match heard(&message, polkit.as_deref()) {
                Heard::Owner(new) if new != polkit => {
                    // polkit forgets its agents, and whom they were asking for, when it ends.
                    desk.refuse_all();
                    if new.is_some() {
                        register(&connection, &session);
                    }
                    polkit = new;
                }
                Heard::Begin(begin) => {
                    next += 1;
                    match words::request(next, *begin, me, words::person) {
                        Some((request, cookie)) if !cookie.contains('\n') && cookie.len() < LONGEST_COOKIE => desk.add(message, cookie, request),
                        _ => {
                            tracing::warn!("passwords: refused a request that names nobody who could allow it");
                            reply(&connection, &message, Outcome::Refused);
                        }
                    }
                }
                Heard::Cancel(cookie) => {
                    let _ = pollster::block_on(connection.reply(&message.header(), &()));
                    desk.cancel(&cookie);
                }
                Heard::Stranger => {
                    tracing::warn!("passwords: ignoring a call from {:?}, which isn't polkit", message.header().sender());
                    let error = ("only polkit may ask",);
                    let _ = pollster::block_on(connection.reply_error(&message.header(), "org.freedesktop.DBus.Error.AccessDenied", &error));
                }
                Heard::Unknown => {
                    let error = ("there is no such method",);
                    let _ = pollster::block_on(connection.reply_error(&message.header(), "org.freedesktop.DBus.Error.UnknownMethod", &error));
                }
                Heard::Owner(_) | Heard::Nothing => {}
            },
            Input::Said { attempt, line } => desk.said(attempt, line),
            Input::Answer { id, secret } => desk.answer(id, secret),
            Input::Person { id, index } => desk.choose(id, index),
            Input::Again { id } if desk.is_asked(id) => desk.try_once(),
            Input::Refuse { id } if desk.is_asked(id) => desk.finish(Outcome::Refused),
            Input::Again { .. } | Input::Refuse { .. } => {}
            Input::Closed(closed) => {
                desk.closed = closed;
                if closed {
                    desk.refuse_all();
                }
            }
            Input::Stop => break,
        }
    }
    desk.refuse_all();
    let off = (subject(&session), AGENT_PATH);
    let _ = pollster::block_on(connection.call_method(Some(SERVICE), AUTHORITY_PATH, Some(AUTHORITY), "UnregisterAuthenticationAgent", &off));
    let _ = pollster::block_on(connection.close());
}

enum Heard {
    Begin(Box<words::Begin>),
    Cancel(String),
    Owner(Option<String>),
    Stranger,
    Unknown,
    Nothing,
}

/// Who may say what: polkit asks, and the bus tells who polkit is.
fn heard(message: &Message, polkit: Option<&str>) -> Heard {
    let header = message.header();
    let (sender, member) = (header.sender().map(|sender| sender.as_str()), header.member().map(|member| member.as_str()));
    if message.message_type() == MessageType::Signal {
        return match message.body().deserialize::<(String, String, String)>() {
            Ok((name, _, new)) if sender == Some("org.freedesktop.DBus") && member == Some("NameOwnerChanged") && name == SERVICE => {
                Heard::Owner(Some(new).filter(|new| !new.is_empty()))
            }
            _ => Heard::Nothing,
        };
    }
    if message.message_type() != MessageType::MethodCall {
        return Heard::Nothing;
    }
    let ours = header.path().is_some_and(|path| path.as_str() == AGENT_PATH) && header.interface().is_none_or(|name| name.as_str() == AGENT);
    match member {
        Some("BeginAuthentication" | "CancelAuthentication") if ours && (sender.is_none() || sender != polkit) => Heard::Stranger,
        Some("BeginAuthentication") if ours => message.body().deserialize().map_or(Heard::Unknown, |begin| Heard::Begin(Box::new(begin))),
        Some("CancelAuthentication") if ours => message.body().deserialize::<String>().map_or(Heard::Unknown, Heard::Cancel),
        _ => Heard::Unknown,
    }
}

fn reply(connection: &Connection, call: &Message, outcome: Outcome) {
    let header = call.header();
    let sent = pollster::block_on(async {
        match outcome {
            Outcome::Allowed => connection.reply(&header, &()).await,
            Outcome::Refused => connection.reply_error(&header, CANCELLED, &("it was not allowed",)).await,
        }
    });
    if let Err(err) = sent {
        tracing::warn!("passwords: polkit could not be answered: {err}");
    }
}

/// Hands every call and every change of polkit's owner to the thread that answers.
fn listen(connection: &Connection, own: Sender<Input>) -> bool {
    let rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")
        .and_then(|rule| rule.interface("org.freedesktop.DBus"))
        .and_then(|rule| rule.member("NameOwnerChanged"))
        .and_then(|rule| rule.add_arg(SERVICE))
        .map(|rule| rule.build());
    let calls = MatchRule::builder().msg_type(MessageType::MethodCall).build();
    let streams = pollster::block_on(async {
        let owners = MessageStream::for_match_rule(rule?, connection, Some(64)).await?;
        let calls = MessageStream::for_match_rule(calls, connection, Some(64)).await?;
        Ok::<_, zbus::Error>(stream::select(owners, calls))
    });
    let mut streams = match streams {
        Ok(streams) => streams,
        Err(err) => {
            tracing::warn!("passwords: cannot listen for polkit: {err}");
            return false;
        }
    };
    let listening = std::thread::Builder::new().name("spatil-polkit-bus".into()).spawn(move || {
        pollster::block_on(async move {
            while let Some(message) = streams.next().await {
                if message.is_ok_and(|message| own.send(Input::Bus(message)).is_err()) {
                    return;
                }
            }
            let _ = own.send(Input::Stop);
        });
    });
    listening.is_ok()
}

async fn owner(connection: &Connection) -> Option<String> {
    let bus = Some("org.freedesktop.DBus");
    connection.call_method(bus, "/org/freedesktop/DBus", bus, "GetNameOwner", &(SERVICE,)).await.ok()?.body().deserialize().ok()
}

fn subject(session: &str) -> (&'static str, HashMap<&'static str, Value<'_>>) {
    ("unix-session", HashMap::from([("session-id", Value::from(session))]))
}

fn register(connection: &Connection, session: &str) {
    let locale = crate::apps::locale().unwrap_or_else(|| "C".into());
    let on = (subject(session), locale, AGENT_PATH);
    match pollster::block_on(connection.call_method(Some(SERVICE), AUTHORITY_PATH, Some(AUTHORITY), "RegisterAuthenticationAgent", &on)) {
        Ok(_) => tracing::info!("passwords: Spatil asks for them"),
        Err(zbus::Error::MethodError(_, Some(why), _)) if why.contains("already exists") => {
            tracing::info!("passwords: another program already asks for them, so Spatil doesn't");
        }
        Err(err) => tracing::info!("passwords: polkit isn't there, so apps can't ask for one: {err}"),
    }
}

#[cfg(test)]
#[path = "tests/polkit.rs"]
mod tests;
