//! logind for the Power panel: our session, Can* gating, session actions under dry-run, and inhibitors.

use std::sync::mpsc::Receiver;

use calloop::channel::Sender;
use futures_util::stream::{self, StreamExt};
use zbus::message::Type as MessageType;
use zbus::zvariant::{OwnedFd, OwnedObjectPath};
use zbus::{Connection, MatchRule, MessageStream};

const SERVICE: &str = "org.freedesktop.login1";
const MANAGER_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const AUTO_PATH: &str = "/org/freedesktop/login1/session/auto";

/// Nested (winit) always dry-runs; `SPATIL_SESSION_DRY_RUN=1` forces it on DRM too.
pub fn dry_run(nested: bool, env: Option<&str>) -> bool {
    nested || env == Some("1")
}

/// logind's Can* replies: "na", "no" and anything unknown disable the action.
pub fn allowed(reply: &str) -> bool {
    matches!(reply, "yes" | "challenge")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Gates {
    pub sleep: bool,
    pub log_out: bool,
    pub restart: bool,
    pub shut_down: bool,
}

impl Gates {
    pub fn from_replies(can_suspend: &str, can_reboot: &str, can_power_off: &str, have_session: bool) -> Self {
        Self { sleep: allowed(can_suspend), log_out: have_session, restart: allowed(can_reboot), shut_down: allowed(can_power_off) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Suspend,
    Reboot,
    PowerOff,
    TerminateSession,
    LockSession,
}

impl Action {
    pub fn method(self) -> &'static str {
        match self {
            Self::Suspend => "Suspend",
            Self::Reboot => "Reboot",
            Self::PowerOff => "PowerOff",
            Self::TerminateSession => "TerminateSession",
            Self::LockSession => "LockSession",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    /// Suspend/Reboot/PowerOff with `interactive = false`.
    Power(&'static str),
    /// TerminateSession/LockSession on our session id.
    Session(&'static str, String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// The exact line logged instead of calling logind.
    DryRun(String),
    Call(Call),
    NoSession,
}

/// Decides what an action does; only `Plan::Call` ever reaches the bus.
pub fn plan(action: Action, dry_run: bool, session_id: Option<&str>) -> Plan {
    if dry_run {
        return Plan::DryRun(format!("dry-run: {}", action.method()));
    }
    match action {
        Action::Suspend | Action::Reboot | Action::PowerOff => Plan::Call(Call::Power(action.method())),
        Action::TerminateSession | Action::LockSession => match session_id {
            Some(id) => Plan::Call(Call::Session(action.method(), id.to_string())),
            None => Plan::NoSession,
        },
    }
}

/// The compositor's dry-run record, exposed over IPC as `session_state`
/// `{dry_run, dry_run_actions}`. `intercept` runs before anything is sent to the worker, so
/// the log line never depends on the bus.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DryRunLog {
    pub dry_run: bool,
    pub actions: Vec<String>,
}

impl DryRunLog {
    pub fn new(dry_run: bool) -> Self {
        Self { dry_run, actions: Vec::new() }
    }

    /// Under dry-run: logs `dry-run: <Method>`, records the method and returns true (send nothing).
    pub fn intercept(&mut self, action: Action) -> bool {
        let Plan::DryRun(line) = plan(action, self.dry_run, None) else { return false };
        tracing::info!("{line}");
        self.actions.push(action.method().to_string());
        true
    }
}

/// The session path to call `SetLockedHint` on; never under dry-run.
pub fn locked_hint_target(dry_run: bool, session: Option<&Session>) -> Option<&str> {
    session.filter(|_| !dry_run).map(|s| s.path.as_str())
}

/// What the Keep awake toggle reads: the inhibitor's state, or under dry-run what was asked.
pub fn keep_awake_reading(dry_run: bool, wanted: bool, held: bool) -> bool {
    if dry_run { wanted } else { held }
}

/// The note for a failed action, from the D-Bus error name if there is one.
pub fn failure_note(action: Action, error_name: Option<&str>) -> String {
    let verb = match action {
        Action::Suspend => "sleep",
        Action::Reboot => "restart",
        Action::PowerOff => "shut down",
        Action::TerminateSession => "log out",
        Action::LockSession => "lock",
    };
    let why = match error_name {
        // A "challenge" answer with interactive=false comes back as this.
        Some("org.freedesktop.DBus.Error.InteractiveAuthorizationRequired" | "org.freedesktop.DBus.Error.AccessDenied") => {
            ": permission required"
        }
        Some("org.freedesktop.login1.OperationInProgress") => ": already in progress",
        _ => "",
    };
    format!("Couldn't {verb}{why}")
}

fn error_name(err: &zbus::Error) -> Option<&str> {
    match err {
        zbus::Error::MethodError(name, _, _) => Some(name.as_str()),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inhibitor {
    /// Keep awake: "idle:sleep", block.
    KeepAwake,
    /// Lock before sleep: "sleep", delay, released once the lock is up.
    SleepDelay,
    /// The power key opens the Session panel: "handle-power-key", block, for Spatil's life.
    PowerKey,
}

impl Inhibitor {
    pub fn args(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::KeepAwake => ("idle:sleep", "Spatil", "Keep awake", "block"),
            Self::SleepDelay => ("sleep", "Spatil", "Lock the screen before sleep", "delay"),
            Self::PowerKey => ("handle-power-key", "Spatil", "The power key opens the Session panel", "block"),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::KeepAwake => "Inhibit idle:sleep",
            Self::SleepDelay => "Inhibit sleep delay",
            Self::PowerKey => "Inhibit handle-power-key",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Take,
    Release,
    DryRun(String),
    Nothing,
}

/// Dry-run, except the power-key inhibitor while the power button is borrowed.
pub fn inhibit_dry_run(kind: Inhibitor, dry_run: bool, power_key_live: bool) -> bool {
    dry_run && !(kind == Inhibitor::PowerKey && power_key_live)
}

/// Whether to take, close, or only log an inhibitor, given whether one is already held.
pub fn inhibit_step(kind: Inhibitor, want: bool, held: bool, dry_run: bool) -> Step {
    match (want, held) {
        (true, true) | (false, false) => Step::Nothing,
        (false, true) => Step::Release,
        (true, false) if dry_run => Step::DryRun(format!("dry-run: {}", kind.label())),
        (true, false) => Step::Take,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    ById(String),
    ByPid(u32),
    Auto,
}

/// Session lookups in order: XDG_SESSION_ID, our pid, then logind's "auto" session.
pub fn lookups(session_env: Option<&str>, pid: u32) -> Vec<Lookup> {
    let mut out = Vec::new();
    if let Some(id) = session_env.filter(|id| !id.is_empty()) {
        out.push(Lookup::ById(id.to_string()));
    }
    out.push(Lookup::ByPid(pid));
    out.push(Lookup::Auto);
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub dry_run: bool,
    pub lock_before_sleep: bool,
    /// Hold the power-key inhibitor from the start.
    pub power_key: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogindRequest {
    Perform(Action),
    KeepAwake(bool),
    /// Can* is not signalled; re-read it when the Power panel opens.
    RefreshGates,
    /// The lock surface is up after PrepareForSleep(true): release the sleep delay.
    SleepLocked,
    /// Sent by the worker itself on PrepareForSleep(false): retake the sleep delay.
    Resumed,
    /// Session.SetLockedHint, on lock and unlock.
    LockedHint(bool),
    /// Take or drop the power-key inhibitor.
    PowerKey(bool),
    /// The real power button is borrowed by nested Spatil: the power-key inhibitor is taken for
    /// real even under dry-run, so the key reaches Spatil instead of powering off.
    PowerKeyLive(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogindEvent {
    /// No system bus or no logind: only Lock (local) works.
    Unavailable,
    Gates(Gates),
    Lock,
    Unlock,
    PrepareForSleep(bool),
    /// Keep awake as the toggle should read; under dry-run, the wanted state.
    KeepAwake(bool),
    /// logind accepted the action; on TerminateSession the compositor quits.
    Done(Action),
    /// The action failed; the text is a note the UI can show (`failure_note`).
    Failed(Action, String),
}

pub fn spawn(config: Config, events: Sender<LogindEvent>) -> Option<std::sync::mpsc::Sender<LogindRequest>> {
    let (requests, incoming) = std::sync::mpsc::channel();
    let resumed = requests.clone();
    std::thread::Builder::new()
        .name("spatil-logind".into())
        .spawn(move || run(config, events, incoming, resumed))
        .map_err(|err| tracing::warn!("could not start the logind thread: {err}"))
        .ok()?;
    Some(requests)
}

fn run(config: Config, events: Sender<LogindEvent>, requests: Receiver<LogindRequest>, resumed: std::sync::mpsc::Sender<LogindRequest>) {
    pollster::block_on(async move {
        let (connection, session) = match connect().await {
            Some((connection, session, gates)) => {
                tracing::info!("logind: session {:?}, {gates:?}, dry-run {}", session.as_ref().map(|s| &s.id), config.dry_run);
                let _ = events.send(LogindEvent::Gates(gates));
                (Some(connection), session)
            }
            None => {
                let _ = events.send(LogindEvent::Unavailable);
                (None, None)
            }
        };
        // Requests are served even without logind, so dry-run lines still appear.
        let rpc = Rpc {
            connection: connection.clone(),
            events: events.clone(),
            config,
            session: session.clone(),
            keep_awake: None,
            sleep_delay: None,
            power_key: None,
            power_key_wanted: config.power_key,
            power_key_live: false,
        };
        let _ = std::thread::Builder::new().name("spatil-logind-rpc".into()).spawn(move || rpc.serve(requests));

        if let Some(connection) = connection {
            watch(&connection, session.as_ref(), &events, &resumed).await;
        }
    });
}

async fn connect() -> Option<(Connection, Option<Session>, Gates)> {
    let connection = match Connection::system().await {
        Ok(connection) => connection,
        Err(err) => {
            tracing::info!("no system bus ({err}); session actions are unavailable");
            return None;
        }
    };
    let env = std::env::var("XDG_SESSION_ID").ok();
    let session = resolve(&connection, &lookups(env.as_deref(), std::process::id())).await;
    let Some(gates) = read_gates(&connection, session.is_some()).await else {
        tracing::info!("logind is not on the system bus; session actions are unavailable");
        return None;
    };
    Some((connection, session, gates))
}

async fn resolve(connection: &Connection, lookups: &[Lookup]) -> Option<Session> {
    for lookup in lookups {
        let path = match lookup {
            Lookup::ById(id) => manager_path(connection, "GetSession", &(id.as_str(),)).await,
            Lookup::ByPid(pid) => manager_path(connection, "GetSessionByPID", &(*pid,)).await,
            Lookup::Auto => Some(AUTO_PATH.to_string()),
        };
        let Some(path) = path else { continue };
        let Some(id) = session_id(connection, &path).await else { continue };
        // Lock/Unlock are emitted on the real object path, never on .../session/auto.
        let path = if path == AUTO_PATH { manager_path(connection, "GetSession", &(id.as_str(),)).await.unwrap_or(path) } else { path };
        return Some(Session { id, path });
    }
    None
}

async fn manager_path<B>(connection: &Connection, method: &str, body: &B) -> Option<String>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let reply = connection.call_method(Some(SERVICE), MANAGER_PATH, Some(MANAGER), method, body).await.ok()?;
    reply.body().deserialize::<OwnedObjectPath>().ok().map(|p| p.to_string())
}

async fn session_id(connection: &Connection, path: &str) -> Option<String> {
    let reply = connection
        .call_method(Some(SERVICE), path, Some("org.freedesktop.DBus.Properties"), "Get", &(SESSION, "Id"))
        .await
        .ok()?;
    let value: zbus::zvariant::OwnedValue = reply.body().deserialize().ok()?;
    value.downcast_ref::<String>().ok()
}

async fn can(connection: &Connection, method: &str) -> Option<String> {
    let reply = connection.call_method(Some(SERVICE), MANAGER_PATH, Some(MANAGER), method, &()).await.ok()?;
    reply.body().deserialize::<String>().ok()
}

async fn read_gates(connection: &Connection, have_session: bool) -> Option<Gates> {
    let suspend = can(connection, "CanSuspend").await?;
    let reboot = can(connection, "CanReboot").await.unwrap_or_default();
    let power_off = can(connection, "CanPowerOff").await.unwrap_or_default();
    Some(Gates::from_replies(&suspend, &reboot, &power_off, have_session))
}

fn signal_rule(path: &str, interface: &'static str, member: &'static str) -> Option<MatchRule<'static>> {
    MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(SERVICE)
        .and_then(|b| b.path(path.to_string()))
        .and_then(|b| b.interface(interface))
        .and_then(|b| b.member(member))
        .map(|b| b.build())
        .ok()
}

/// Only a broadcast from logind's current unique name counts. The bus fills in a signal's true
/// sender but lets anyone send one, and delivers a unicast signal whatever our match rules say,
/// so a forged `Unlock` aimed at us would otherwise unlock the session.
pub fn accept_signal(sender: Option<&str>, destination: Option<&str>, owner: Option<&str>) -> bool {
    destination.is_none() && sender.is_some() && sender == owner
}

async fn logind_owner(connection: &Connection) -> Option<String> {
    let reply = connection
        .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetNameOwner", &(SERVICE,))
        .await
        .ok()?;
    reply.body().deserialize::<String>().ok()
}

fn owner_rule() -> Option<MatchRule<'static>> {
    MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")
        .and_then(|b| b.interface("org.freedesktop.DBus"))
        .and_then(|b| b.member("NameOwnerChanged"))
        .and_then(|b| b.add_arg(SERVICE))
        .map(|b| b.build())
        .ok()
}

async fn watch(
    connection: &Connection,
    session: Option<&Session>,
    events: &Sender<LogindEvent>,
    resumed: &std::sync::mpsc::Sender<LogindRequest>,
) {
    let mut rules = vec![owner_rule(), signal_rule(MANAGER_PATH, MANAGER, "PrepareForSleep")];
    if let Some(session) = session {
        rules.push(signal_rule(&session.path, SESSION, "Lock"));
        rules.push(signal_rule(&session.path, SESSION, "Unlock"));
    }
    let mut streams = Vec::new();
    for rule in rules.into_iter().flatten() {
        match MessageStream::for_match_rule(rule, connection, Some(1024)).await {
            Ok(stream) => streams.push(stream),
            Err(err) => tracing::warn!("logind: cannot watch a signal: {err}"),
        }
    }
    // Subscribed before asking, so an owner change in between is not missed.
    let mut owner = logind_owner(connection).await;
    let mut signals = stream::select_all(streams);
    while let Some(message) = signals.next().await {
        let Ok(message) = message else { continue };
        let header = message.header();
        if header.member().is_some_and(|m| m.as_str() == "NameOwnerChanged") {
            // Only the bus itself may send this, and the daemon never lets a client claim its name.
            if header.sender().is_some_and(|s| s.as_str() == "org.freedesktop.DBus")
                && let Ok((_, _, new)) = message.body().deserialize::<(String, String, String)>()
            {
                owner = Some(new).filter(|n| !n.is_empty());
            }
            continue;
        }
        let (sender, destination) = (header.sender().map(|s| s.to_string()), header.destination().map(|d| d.to_string()));
        if !accept_signal(sender.as_deref(), destination.as_deref(), owner.as_deref()) {
            tracing::warn!("logind: ignoring {:?} from {sender:?} (logind is {owner:?})", header.member());
            continue;
        }
        let event = match header.member().map(|m| m.as_str()) {
            Some("Lock") => LogindEvent::Lock,
            Some("Unlock") => LogindEvent::Unlock,
            Some("PrepareForSleep") => match message.body().deserialize::<bool>() {
                Ok(start) => LogindEvent::PrepareForSleep(start),
                Err(_) => continue,
            },
            _ => continue,
        };
        tracing::info!("logind: {event:?}");
        if event == LogindEvent::PrepareForSleep(false) {
            let _ = resumed.send(LogindRequest::Resumed);
        }
        let _ = events.send(event);
    }
}

struct Rpc {
    connection: Option<Connection>,
    events: Sender<LogindEvent>,
    config: Config,
    session: Option<Session>,
    /// Closing (dropping) an inhibitor's fd releases it.
    keep_awake: Option<OwnedFd>,
    sleep_delay: Option<OwnedFd>,
    power_key: Option<OwnedFd>,
    power_key_wanted: bool,
    power_key_live: bool,
}

impl Rpc {
    fn serve(mut self, requests: Receiver<LogindRequest>) {
        if self.config.lock_before_sleep {
            pollster::block_on(self.inhibit(Inhibitor::SleepDelay, true));
        }
        if self.config.power_key {
            pollster::block_on(self.inhibit(Inhibitor::PowerKey, true));
        }
        while let Ok(request) = requests.recv() {
            pollster::block_on(self.handle(request));
        }
    }

    async fn handle(&mut self, request: LogindRequest) {
        match request {
            LogindRequest::Perform(action) => self.perform(action).await,
            LogindRequest::KeepAwake(on) => {
                self.inhibit(Inhibitor::KeepAwake, on).await;
                let _ = self.events.send(LogindEvent::KeepAwake(keep_awake_reading(self.config.dry_run, on, self.keep_awake.is_some())));
            }
            LogindRequest::RefreshGates => {
                let Some(connection) = &self.connection else { return };
                if let Some(gates) = read_gates(connection, self.session.is_some()).await {
                    let _ = self.events.send(LogindEvent::Gates(gates));
                }
            }
            LogindRequest::LockedHint(locked) => self.locked_hint(locked).await,
            LogindRequest::SleepLocked => self.inhibit(Inhibitor::SleepDelay, false).await,
            LogindRequest::Resumed if self.config.lock_before_sleep => self.inhibit(Inhibitor::SleepDelay, true).await,
            LogindRequest::Resumed => {}
            LogindRequest::PowerKey(on) => {
                self.power_key_wanted = on;
                self.inhibit(Inhibitor::PowerKey, on).await;
            }
            LogindRequest::PowerKeyLive(live) => {
                self.power_key_live = live;
                // Whatever is held was taken under the other rule; start again under this one.
                self.power_key = None;
                self.inhibit(Inhibitor::PowerKey, self.power_key_wanted).await;
            }
        }
    }

    async fn perform(&mut self, action: Action) {
        let call = match plan(action, self.config.dry_run, self.session.as_ref().map(|s| s.id.as_str())) {
            Plan::DryRun(line) => {
                tracing::info!("{line}");
                return;
            }
            Plan::NoSession => {
                tracing::warn!("logind: {} needs our session, which logind did not report", action.method());
                let _ = self.events.send(LogindEvent::Failed(action, failure_note(action, None)));
                return;
            }
            Plan::Call(call) => call,
        };
        let Some(connection) = &self.connection else {
            tracing::warn!("logind: {} needs logind, which is unavailable", action.method());
            let _ = self.events.send(LogindEvent::Failed(action, failure_note(action, None)));
            return;
        };
        let reply = match &call {
            Call::Power(method) => connection.call_method(Some(SERVICE), MANAGER_PATH, Some(MANAGER), *method, &(false,)).await,
            Call::Session(method, id) => connection.call_method(Some(SERVICE), MANAGER_PATH, Some(MANAGER), *method, &(id.as_str(),)).await,
        };
        match reply {
            Ok(_) => {
                tracing::info!("logind: {}", action.method());
                let _ = self.events.send(LogindEvent::Done(action));
            }
            Err(err) => {
                tracing::warn!("logind: {} failed: {err}", action.method());
                let _ = self.events.send(LogindEvent::Failed(action, failure_note(action, error_name(&err))));
            }
        }
    }

    async fn inhibit(&mut self, kind: Inhibitor, want: bool) {
        let held = match kind {
            Inhibitor::KeepAwake => self.keep_awake.is_some(),
            Inhibitor::SleepDelay => self.sleep_delay.is_some(),
            Inhibitor::PowerKey => self.power_key.is_some(),
        };
        let slot = match kind {
            Inhibitor::KeepAwake => &mut self.keep_awake,
            Inhibitor::SleepDelay => &mut self.sleep_delay,
            Inhibitor::PowerKey => &mut self.power_key,
        };
        match inhibit_step(kind, want, held, inhibit_dry_run(kind, self.config.dry_run, self.power_key_live)) {
            Step::Nothing => {}
            Step::DryRun(line) => tracing::info!("{line}"),
            Step::Release => *slot = None,
            Step::Take => {
                let Some(connection) = &self.connection else {
                    tracing::warn!("logind: {} needs logind, which is unavailable", kind.label());
                    return;
                };
                let reply = connection.call_method(Some(SERVICE), MANAGER_PATH, Some(MANAGER), "Inhibit", &kind.args()).await;
                match reply.and_then(|r| r.body().deserialize::<OwnedFd>()) {
                    Ok(fd) => *slot = Some(fd),
                    Err(err) => tracing::warn!("logind: {} failed: {err}", kind.label()),
                }
            }
        }
    }

    async fn locked_hint(&self, locked: bool) {
        let Some(path) = locked_hint_target(self.config.dry_run, self.session.as_ref()) else {
            tracing::debug!("logind: SetLockedHint({locked}) skipped");
            return;
        };
        let Some(connection) = &self.connection else { return };
        if let Err(err) = connection.call_method(Some(SERVICE), path, Some(SESSION), "SetLockedHint", &(locked,)).await {
            tracing::warn!("logind: SetLockedHint({locked}) failed: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_logind_broadcasts_are_believed() {
        let owner = Some(":1.4");
        assert!(accept_signal(Some(":1.4"), None, owner));
        assert!(!accept_signal(Some(":1.99"), None, owner), "another client's forged Unlock");
        assert!(!accept_signal(Some(":1.4"), Some(":1.50"), owner), "a unicast signal is never logind's");
        assert!(!accept_signal(Some(":1.4"), None, None), "no logind, no signals");
        assert!(!accept_signal(None, None, owner));
    }

    #[test]
    fn nested_always_dry_runs_and_the_env_forces_it_on_drm() {
        assert!(dry_run(true, None));
        assert!(dry_run(true, Some("0")), "nested ignores the env");
        assert!(dry_run(false, Some("1")));
        assert!(!dry_run(false, None));
        assert!(!dry_run(false, Some("0")));
        assert!(!dry_run(false, Some("")));
        assert!(!dry_run(false, Some("yes")), "only 1 forces it");
    }

    #[test]
    fn only_yes_and_challenge_enable_an_action() {
        assert!(allowed("yes"));
        assert!(allowed("challenge"));
        for no in ["no", "na", "", "maybe", "Yes"] {
            assert!(!allowed(no), "{no:?}");
        }
    }

    #[test]
    fn gates_follow_each_can_reply() {
        assert_eq!(Gates::from_replies("yes", "challenge", "no", true), Gates { sleep: true, log_out: true, restart: true, shut_down: false });
        assert_eq!(Gates::from_replies("na", "yes", "yes", false), Gates { sleep: false, log_out: false, restart: true, shut_down: true });
        assert_eq!(Gates::default(), Gates { sleep: false, log_out: false, restart: false, shut_down: false });
    }

    #[test]
    fn dry_run_only_logs_every_action() {
        for (action, line) in [
            (Action::Suspend, "dry-run: Suspend"),
            (Action::Reboot, "dry-run: Reboot"),
            (Action::PowerOff, "dry-run: PowerOff"),
            (Action::TerminateSession, "dry-run: TerminateSession"),
            (Action::LockSession, "dry-run: LockSession"),
        ] {
            assert_eq!(plan(action, true, Some("3")), Plan::DryRun(line.to_string()));
            assert_eq!(plan(action, true, None), Plan::DryRun(line.to_string()), "even without a session");
        }
    }

    #[test]
    fn live_actions_call_logind() {
        assert_eq!(plan(Action::Suspend, false, None), Plan::Call(Call::Power("Suspend")));
        assert_eq!(plan(Action::Reboot, false, Some("3")), Plan::Call(Call::Power("Reboot")));
        assert_eq!(plan(Action::PowerOff, false, Some("3")), Plan::Call(Call::Power("PowerOff")));
        assert_eq!(plan(Action::TerminateSession, false, Some("3")), Plan::Call(Call::Session("TerminateSession", "3".into())));
        assert_eq!(plan(Action::LockSession, false, Some("c2")), Plan::Call(Call::Session("LockSession", "c2".into())));
        assert_eq!(plan(Action::TerminateSession, false, None), Plan::NoSession);
    }

    #[test]
    fn the_dry_run_log_records_without_a_bus() {
        let mut log = DryRunLog::new(true);
        assert!(log.intercept(Action::Suspend));
        assert!(log.intercept(Action::TerminateSession), "log out only logs; Spatil keeps running");
        assert!(log.intercept(Action::PowerOff));
        assert_eq!(log.actions, vec!["Suspend", "TerminateSession", "PowerOff"]);
        let mut live = DryRunLog::new(false);
        assert!(!live.intercept(Action::Reboot), "a live action goes on to the worker");
        assert!(live.actions.is_empty());
    }

    #[test]
    fn a_dry_run_keep_awake_reads_as_asked() {
        assert!(keep_awake_reading(true, true, false), "the toggle must not turn itself off");
        assert!(!keep_awake_reading(true, false, false));
        assert!(!keep_awake_reading(false, true, false), "live: only a held fd reads on");
        assert!(keep_awake_reading(false, true, true));
    }

    #[test]
    fn failures_read_as_notes() {
        let auth = Some("org.freedesktop.DBus.Error.InteractiveAuthorizationRequired");
        assert_eq!(failure_note(Action::Reboot, auth), "Couldn't restart: permission required");
        assert_eq!(failure_note(Action::PowerOff, Some("org.freedesktop.DBus.Error.AccessDenied")), "Couldn't shut down: permission required");
        assert_eq!(failure_note(Action::Suspend, Some("org.freedesktop.login1.OperationInProgress")), "Couldn't sleep: already in progress");
        assert_eq!(failure_note(Action::TerminateSession, None), "Couldn't log out");
        assert_eq!(failure_note(Action::LockSession, Some("org.example.Other")), "Couldn't lock");
    }

    #[test]
    fn the_locked_hint_is_skipped_under_dry_run() {
        let session = Session { id: "3".into(), path: "/org/freedesktop/login1/session/_33".into() };
        assert_eq!(locked_hint_target(false, Some(&session)), Some("/org/freedesktop/login1/session/_33"));
        assert_eq!(locked_hint_target(true, Some(&session)), None);
        assert_eq!(locked_hint_target(false, None), None);
    }

    #[test]
    fn keep_awake_takes_and_releases_once() {
        let k = Inhibitor::KeepAwake;
        assert_eq!(inhibit_step(k, true, false, false), Step::Take);
        assert_eq!(inhibit_step(k, true, true, false), Step::Nothing);
        assert_eq!(inhibit_step(k, false, true, false), Step::Release);
        assert_eq!(inhibit_step(k, false, false, false), Step::Nothing);
    }

    #[test]
    fn dry_run_never_takes_an_inhibitor() {
        assert_eq!(inhibit_step(Inhibitor::KeepAwake, true, false, true), Step::DryRun("dry-run: Inhibit idle:sleep".into()));
        assert_eq!(inhibit_step(Inhibitor::SleepDelay, true, false, true), Step::DryRun("dry-run: Inhibit sleep delay".into()));
        assert_eq!(inhibit_step(Inhibitor::KeepAwake, false, false, true), Step::Nothing);
        for want in [true, false] {
            assert_ne!(inhibit_step(Inhibitor::KeepAwake, want, false, true), Step::Take);
        }
    }

    #[test]
    fn a_borrowed_power_button_takes_only_the_power_key_inhibitor_for_real() {
        assert!(!inhibit_dry_run(Inhibitor::PowerKey, true, true));
        assert!(inhibit_dry_run(Inhibitor::PowerKey, true, false));
        assert!(inhibit_dry_run(Inhibitor::KeepAwake, true, true), "keep awake still dry-runs");
        assert!(inhibit_dry_run(Inhibitor::SleepDelay, true, true));
        assert!(!inhibit_dry_run(Inhibitor::KeepAwake, false, false), "DRM is never dry-run");
    }

    #[test]
    fn the_inhibitors_are_as_specified() {
        assert_eq!(Inhibitor::KeepAwake.args(), ("idle:sleep", "Spatil", "Keep awake", "block"));
        assert_eq!(Inhibitor::SleepDelay.args().3, "delay");
        let (what, _, _, mode) = Inhibitor::PowerKey.args();
        assert_eq!((what, mode), ("handle-power-key", "block"));
        assert_eq!(
            inhibit_step(Inhibitor::PowerKey, true, false, true),
            Step::DryRun("dry-run: Inhibit handle-power-key".into())
        );
    }

    #[test]
    fn the_session_is_looked_up_by_id_then_pid_then_auto() {
        assert_eq!(lookups(Some("3"), 42), vec![Lookup::ById("3".into()), Lookup::ByPid(42), Lookup::Auto]);
        assert_eq!(lookups(None, 42), vec![Lookup::ByPid(42), Lookup::Auto]);
        assert_eq!(lookups(Some(""), 42), vec![Lookup::ByPid(42), Lookup::Auto]);
    }
}
