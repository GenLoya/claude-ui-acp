//! Runs one Claude Code session over ACP, in its own adapter process.

mod discovery;
mod translate;

use std::{
    collections::{HashMap, VecDeque},
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering},
    },
};

use agent_client_protocol::{
    AcpAgent, AcpAgentConfig, Agent, Client, Error, ErrorCode, LineDirection, UntypedMessage,
    schema::ProtocolVersion,
    v1::{
        ConnectionTo, Responder,
        schema::{
            CancelNotification, ClientCapabilities, ClientSessionCapabilities,
            CompactionCapabilities, CreateElicitationRequest, CreateElicitationResponse,
            DeleteSessionRequest, ElicitationCapabilities, ElicitationFormCapabilities,
            FileSystemCapabilities, ForkSessionRequest, Implementation, InitializeRequest,
            InitializeResponse, ListSessionsRequest, LoadSessionRequest, Meta, NewSessionRequest,
            NoticeCapabilities, PromptRequest, ReadTextFileRequest, ReadTextFileResponse,
            RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse,
            ResumeSessionRequest, SelectedPermissionOutcome, SessionId,
            SetSessionConfigOptionRequest, SetSessionTitleRequest, SystemPrompt,
            WriteTextFileRequest, WriteTextFileResponse,
        },
    },
};
use chrono::{DateTime, Utc};
use domain::{
    chat::{Message, Update},
    command::SlashCommand,
    form::FormAnswer,
    options::{OptionKind, SessionOption},
    usage::{ContextUse, UsageWindow},
};
use futures::{
    FutureExt as _, StreamExt as _,
    channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
};
use serde_json::json;

pub use discovery::{adapter_command, command_line};

/// The oldest adapter whose extensions the translation was checked with.
const MIN_ADAPTER: [u32; 3] = [0, 117, 0];

/// How many of the adapter's last stderr lines an error shows.
const STDERR_LINES: usize = 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Starts a turn, or joins the one that runs.
    Prompt(Message),
    /// Stops the running turn.
    Cancel,
    /// Answers the permission request `id`.
    Answer {
        id: String,
        option: String,
    },
    /// Answers the form `id`.
    AnswerForm {
        id: String,
        answer: FormAnswer,
    },
    /// Gives the session another title.
    Rename(String),
    /// Picks the choice `value` of a [`SessionOption`].
    SetOption {
        option: String,
        value: String,
    },
    RefreshUsage,
}

/// The session that [`open_session`] opens.
#[derive(Clone, Debug, PartialEq)]
pub enum Start {
    New {
        /// Added to Claude Code's own system prompt.
        role: Option<String>,
        model: Option<String>,
    },
    /// Reopens a past session, whose chat arrives before [`Event::Opened`].
    Resume {
        session_id: String,
        role: Option<String>,
    },
    /// Goes on with a session whose chat the app still has.
    Reconnect {
        session_id: String,
        role: Option<String>,
    },
    /// Opens a copy of a session. The chat arrives before [`Event::Opened`].
    Fork {
        session_id: String,
        role: Option<String>,
    },
}

/// What the agent supports beyond the basics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features {
    /// In prompts.
    pub images: bool,
    pub rename: bool,
    pub delete: bool,
    pub fork: bool,
    /// Going on with a session without loading its chat.
    pub resume: bool,
}

/// What the agent tells about the session, which is not part of the chat.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentNotice {
    pub severity: Severity,
    pub title: String,
    pub description: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

/// Claude Code's own history, by folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    pub features: Features,
    pub sessions: Vec<(PathBuf, Vec<PastSession>)>,
}

/// A session in Claude Code's own history.
#[derive(Clone, Debug, PartialEq)]
pub struct PastSession {
    pub id: String,
    pub title: Option<String>,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Features(Features),
    Opened {
        session_id: String,
    },
    Title(String),
    Chat(Update),
    Usage(Vec<UsageWindow>),
    /// Every option of the session, with its active choice.
    Options(Vec<SessionOption>),
    /// The id of the active mode.
    Mode(String),
    Commands(Vec<SlashCommand>),
    Context(ContextUse),
    AgentNotice(AgentNotice),
    /// Something failed that the session survives.
    Notice(String),
    LoginRequired,
    /// The adapter did not start, or broke off. No event follows.
    Failed(Failure),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// The command that runs the adapter.
    pub command: String,
    pub message: String,
    pub stderr: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` failed: {}", self.command, self.message)?;
        if !self.stderr.is_empty() {
            write!(f, "\n{}", self.stderr)?;
        }
        Ok(())
    }
}

/// Opens a session in `cwd`.
///
/// The returned future runs the session: spawn it on an executor. It ends when
/// the command sender is dropped or after [`Event::Failed`]. Ending or dropping
/// it stops the adapter process.
pub fn open_session(
    adapter: AcpAgentConfig,
    cwd: PathBuf,
    start: Start,
) -> (
    UnboundedSender<Command>,
    UnboundedReceiver<Event>,
    impl Future<Output = ()> + Send,
) {
    let (command_sender, commands) = unbounded();
    let (event_sender, events) = unbounded();
    (
        command_sender,
        events,
        run(adapter, cwd, start, commands, Events(event_sender)),
    )
}

/// Reads the past sessions of each folder, newest first.
pub async fn list_sessions(
    adapter: AcpAgentConfig,
    folders: Vec<PathBuf>,
) -> Result<History, Failure> {
    ask_once(adapter, async move |cx, features| {
        let mut sessions = Vec::new();
        for folder in folders {
            let request = ListSessionsRequest::new().cwd(folder.clone());
            let response = cx.send_request(request).block_task().await?;
            sessions.push((folder, translate::past_sessions(response.sessions)));
        }
        Ok(History { features, sessions })
    })
    .await
}

/// Gives a session that does not run here another title.
pub async fn rename_session(
    adapter: AcpAgentConfig,
    session_id: String,
    title: String,
) -> Result<(), Failure> {
    ask_once(adapter, async move |cx, _| {
        let request = SetSessionTitleRequest::new(session_id, title);
        cx.send_request(request).block_task().await.map(drop)
    })
    .await
}

/// Deletes the history of a session, which must not run any more.
pub async fn delete_session(adapter: AcpAgentConfig, session_id: String) -> Result<(), Failure> {
    ask_once(adapter, async move |cx, _| {
        let request = DeleteSessionRequest::new(session_id);
        cx.send_request(request).block_task().await.map(drop)
    })
    .await
}

/// Runs `ask` in an adapter process that ends after it.
async fn ask_once<T>(
    adapter: AcpAgentConfig,
    ask: impl AsyncFnOnce(ConnectionTo<Agent>, Features) -> Result<T, Error> + Send,
) -> Result<T, Failure>
where
    T: Send,
{
    let command = discovery::command_line(&adapter);
    let (agent, stderr) = watched_agent(adapter);
    Client
        .v1()
        .name("claude-ui")
        .connect_with(agent, async move |cx: ConnectionTo<Agent>| {
            let features = initialize(&cx).await?;
            ask(cx, features).await
        })
        .await
        .map_err(|error| failure(command, &error, &stderr))
}

#[derive(Clone)]
struct Events(UnboundedSender<Event>);

impl Events {
    /// A closed receiver means the app dropped the session, which also ends `run`.
    fn send(&self, event: Event) {
        let _ = self.0.unbounded_send(event);
    }

    fn chat(&self, update: Update) {
        self.send(Event::Chat(update));
    }
}

type StderrTail = Arc<Mutex<VecDeque<String>>>;

/// The adapter, and the last lines that it will have written to stderr.
fn watched_agent(adapter: AcpAgentConfig) -> (AcpAgent, StderrTail) {
    let stderr = Arc::new(Mutex::new(VecDeque::new()));
    let agent = AcpAgent::new(adapter).with_debug({
        let stderr = stderr.clone();
        move |line, direction| {
            if matches!(direction, LineDirection::Stderr) {
                let mut lines = stderr.lock().expect("stderr lock");
                if lines.len() == STDERR_LINES {
                    lines.pop_front();
                }
                lines.push_back(line.to_owned());
            }
        }
    });
    (agent, stderr)
}

async fn run(
    adapter: AcpAgentConfig,
    cwd: PathBuf,
    start: Start,
    commands: UnboundedReceiver<Command>,
    events: Events,
) {
    let command = discovery::command_line(&adapter);
    let (agent, stderr) = watched_agent(adapter);
    let requests = Requests::default();

    let result = Client
        .v1()
        .name("claude-ui")
        .on_receive_request(
            {
                let (requests, events) = (requests.clone(), events.clone());
                async move |request: RequestPermissionRequest, responder, _cx| {
                    let id = requests.add(Open::Permission(responder));
                    events.chat(translate::permission_request(id, request));
                    Ok(())
                }
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            {
                let (requests, events) = (requests.clone(), events.clone());
                async move |request: CreateElicitationRequest, responder, _cx| {
                    let id = requests.next_id();
                    match translate::form(id.clone(), request) {
                        Some(form) => {
                            requests.insert(id, Open::Form(responder));
                            events.chat(Update::FormRequested(form));
                            Ok(())
                        }
                        // Only forms are advertised.
                        None => responder.respond(translate::form_response(&FormAnswer::Cancelled)),
                    }
                }
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: ReadTextFileRequest, responder, _cx| {
                responder.respond_with_result(
                    read_text(&request.path, request.line, request.limit)
                        .map(ReadTextFileResponse::new)
                        .map_err(Error::into_internal_error),
                )
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: WriteTextFileRequest, responder, _cx| {
                responder.respond_with_result(
                    write_text(&request.path, &request.content)
                        .map(|()| WriteTextFileResponse::new())
                        .map_err(Error::into_internal_error),
                )
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_notification(
            {
                let events = events.clone();
                async move |message: UntypedMessage, _cx| {
                    if let Some(event) = translate::notification(&message.method, &message.params) {
                        events.send(event);
                    }
                    Ok(())
                }
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, {
            let events = events.clone();
            async move |cx: ConnectionTo<Agent>| {
                serve(cx, cwd, start, commands, requests, events).await
            }
        })
        .await;

    match result {
        Ok(()) => {}
        Err(error) if error.code == ErrorCode::AUTH_REQUIRED => events.send(Event::LoginRequired),
        Err(error) => events.send(Event::Failed(failure(command, &error, &stderr))),
    }
}

fn failure(command: String, error: &Error, stderr: &Mutex<VecDeque<String>>) -> Failure {
    let message = error.to_string();
    let mut stderr = Vec::from(std::mem::take(&mut *stderr.lock().expect("stderr lock")));
    // A nonzero exit already has its stderr in the message.
    stderr.retain(|line| !message.contains(line.trim()));
    Failure {
        command,
        message,
        stderr: stderr.join("\n"),
    }
}

/// What the app supports. Agents send some things only to clients that say so.
pub fn client_capabilities() -> ClientCapabilities {
    let files = FileSystemCapabilities::new()
        .read_text_file(true)
        .write_text_file(true);
    ClientCapabilities::new()
        .fs(files)
        .session(
            ClientSessionCapabilities::new()
                .compaction(CompactionCapabilities::new())
                .notices(NoticeCapabilities::new()),
        )
        .elicitation(ElicitationCapabilities::new().form(ElicitationFormCapabilities::new()))
        // The adapter then sends the output of commands while they run.
        .meta(Meta::from_iter([(
            "terminal_output_delta".into(),
            true.into(),
        )]))
}

async fn initialize(cx: &ConnectionTo<Agent>) -> Result<Features, Error> {
    let initialized = cx
        .send_request(
            InitializeRequest::new(ProtocolVersion::V1)
                .client_capabilities(client_capabilities())
                .client_info(Implementation::new("claude-ui", env!("CARGO_PKG_VERSION"))),
        )
        .block_task()
        .await?;
    check_version(&initialized)?;
    Ok(translate::features(&initialized))
}

/// Opens the session, then carries out commands until their sender is dropped.
async fn serve(
    cx: ConnectionTo<Agent>,
    cwd: PathBuf,
    start: Start,
    mut commands: UnboundedReceiver<Command>,
    requests: Requests,
    events: Events,
) -> Result<(), Error> {
    let features = initialize(&cx).await?;
    events.send(Event::Features(features));

    let prompt = |role: Option<String>| role.map(|role| SystemPrompt::new(vec![role.into()]));
    let (session, options, model) = match start {
        Start::New { role, model } => {
            let request = NewSessionRequest::new(cwd).system_prompt(prompt(role));
            let opened = cx.send_request(request).block_task().await?;
            (opened.session_id, opened.config_options, model)
        }
        Start::Resume { session_id, role } => {
            let session = SessionId::new(session_id);
            let request = LoadSessionRequest::new(session.clone(), cwd).system_prompt(prompt(role));
            let opened = cx.send_request(request).block_task().await?;
            (session, opened.config_options, None)
        }
        Start::Reconnect { session_id, role } => {
            let session = SessionId::new(session_id);
            let request =
                ResumeSessionRequest::new(session.clone(), cwd).system_prompt(prompt(role));
            let opened = cx.send_request(request).block_task().await?;
            (session, opened.config_options, None)
        }
        Start::Fork { session_id, role } => {
            let role = prompt(role);
            let request =
                ForkSessionRequest::new(session_id, cwd.clone()).system_prompt(role.clone());
            let session = cx.send_request(request).block_task().await?.session_id;
            // A fork answers without its chat, and a load sends it.
            let request = LoadSessionRequest::new(session.clone(), cwd).system_prompt(role);
            let opened = cx.send_request(request).block_task().await?;
            (session, opened.config_options, None)
        }
    };
    events.send(Event::Opened {
        session_id: session.to_string(),
    });
    let options = options.map(translate::session_options).unwrap_or_default();
    if let Some(model) = model {
        match options
            .iter()
            .find(|option| option.kind == OptionKind::Model)
        {
            Some(option) => set_option(&cx, &session, option.id.clone(), &model, &events)?,
            None => events.send(Event::Notice(
                "Claude Code offers no choice of model".into(),
            )),
        }
    }
    events.send(Event::Options(options));
    let turns = Turns {
        cx: cx.clone(),
        session,
        requests,
        events,
        running: Arc::default(),
    };
    let Turns {
        session,
        requests,
        events,
        ..
    } = &turns;
    refresh_usage(&cx, events)?;

    let mut queued = 0_u64;
    loop {
        let command = futures::select_biased! {
            command = commands.next() => command,
            () = cx.incoming_closed().fuse() => {
                return Err(Error::internal_error().data("the adapter closed the connection"));
            }
        };
        match command {
            None => return Ok(()),
            Some(Command::Prompt(message)) => {
                if turns.running.load(Ordering::SeqCst) == 0 {
                    events.chat(Update::PromptSent(message.clone()));
                    turns.start(&message)?;
                } else {
                    queued += 1;
                    turns.steer(queued.to_string(), message)?;
                }
            }
            Some(Command::Cancel) => {
                cx.send_notification(CancelNotification::new(session.clone()))?;
                // ACP requires an answer to every request that the cancel leaves open.
                requests.cancel_all()?;
            }
            Some(Command::Answer { id, option }) => {
                if requests.answer_permission(&id, &option)? {
                    events.chat(Update::PermissionAnswered { id, option });
                }
            }
            Some(Command::AnswerForm { id, answer }) => {
                if requests.answer_form(&id, &answer)? {
                    events.chat(Update::FormAnswered { id, answer });
                }
            }
            Some(Command::Rename(title)) => rename(&cx, session, title, events)?,
            Some(Command::SetOption { option, value }) => {
                set_option(&cx, session, option, &value, events)?;
            }
            Some(Command::RefreshUsage) => refresh_usage(&cx, events)?,
        }
    }
}

/// Sends messages to the agent, and follows the turns that they start.
#[derive(Clone)]
struct Turns {
    cx: ConnectionTo<Agent>,
    session: SessionId,
    requests: Requests,
    events: Events,
    /// The prompts without a result yet.
    running: Arc<AtomicUsize>,
}

impl Turns {
    fn start(&self, message: &Message) -> Result<(), Error> {
        self.running.fetch_add(1, Ordering::SeqCst);
        let Self {
            requests,
            events,
            running,
            ..
        } = self.clone();
        // The callback runs in the order of the messages, so after the turn's last update.
        self.cx
            .send_request(PromptRequest::new(
                self.session.clone(),
                translate::content(message),
            ))
            .on_receiving_result(async move |result| {
                if running.fetch_sub(1, Ordering::SeqCst) > 1 {
                    // Another prompt already runs.
                    return Ok(());
                }
                requests.cancel_all()?;
                events.chat(Update::TurnEnded(translate::turn_end(&result)));
                if result.is_err_and(|error| error.code == ErrorCode::AUTH_REQUIRED) {
                    events.send(Event::LoginRequired);
                }
                Ok(())
            })
    }

    /// Gives the running turn a message, which the agent reads after its current step.
    fn steer(&self, id: String, message: Message) -> Result<(), Error> {
        self.events.chat(Update::Queued {
            id: id.clone(),
            message: message.clone(),
        });
        let request = UntypedMessage::new(
            "_session/steering",
            json!({
                "sessionId": self.session,
                "prompt": translate::content(&message),
                // If the turn has just ended, the app starts the next one itself.
                "_meta": { "steering": { "idleBehavior": "promptRequired" } },
            }),
        )?;
        let turns = self.clone();
        self.cx
            .send_request(request)
            .on_receiving_result(async move |result| {
                match result {
                    Ok(result) => {
                        turns.events.chat(Update::QueuedAccepted { id });
                        if result["outcome"] == "promptRequired" {
                            turns.start(&message)?;
                        }
                    }
                    Err(error) => {
                        let reason = error.to_string();
                        turns.events.chat(Update::QueuedRefused { id, reason });
                    }
                }
                Ok(())
            })
    }
}

fn rename(
    cx: &ConnectionTo<Agent>,
    session: &SessionId,
    title: String,
    events: &Events,
) -> Result<(), Error> {
    let events = events.clone();
    cx.send_request(SetSessionTitleRequest::new(session.clone(), title))
        .on_receiving_result(async move |result| {
            events.send(match result {
                Ok(response) => Event::Title(response.title),
                Err(error) => Event::Notice(format!("The session was not renamed: {error}")),
            });
            Ok(())
        })
}

fn set_option(
    cx: &ConnectionTo<Agent>,
    session: &SessionId,
    option: String,
    value: &str,
    events: &Events,
) -> Result<(), Error> {
    let events = events.clone();
    cx.send_request(SetSessionConfigOptionRequest::new(
        session.clone(),
        option,
        value,
    ))
    .on_receiving_result(async move |result| {
        events.send(match result {
            Ok(response) => Event::Options(translate::session_options(response.config_options)),
            Err(error) => Event::Notice(format!("The option was not changed: {error}")),
        });
        Ok(())
    })
}

fn refresh_usage(cx: &ConnectionTo<Agent>, events: &Events) -> Result<(), Error> {
    let events = events.clone();
    cx.send_request(UntypedMessage::new("quota/status", json!({}))?)
        .on_receiving_result(async move |result| {
            match result {
                Ok(quota) => {
                    if let Some(windows) = translate::usage_windows(&quota) {
                        events.send(Event::Usage(windows));
                    }
                }
                // Usage limits are optional: a session works without them.
                Err(error) => eprintln!("cannot read the usage limits: {error}"),
            }
            Ok(())
        })
}

fn check_version(initialized: &InitializeResponse) -> Result<(), Error> {
    let Some(info) = &initialized.agent_info else {
        return Ok(());
    };
    let mut parts = info
        .version
        .split(['.', '-', '+'])
        .map_while(|part| part.parse().ok());
    let version: [u32; 3] = std::array::from_fn(|_| parts.next().unwrap_or(0));
    if version >= MIN_ADAPTER {
        return Ok(());
    }
    let [major, minor, patch] = MIN_ADAPTER;
    Err(Error::internal_error().data(format!(
        "adapter version {} is too old, at least {major}.{minor}.{patch} is needed",
        info.version
    )))
}

/// The agent's requests that wait for the user.
#[derive(Clone, Default)]
struct Requests(Arc<Mutex<Waiting>>);

#[derive(Default)]
struct Waiting {
    added: u64,
    open: HashMap<String, Open>,
}

enum Open {
    Permission(Responder<RequestPermissionResponse>),
    Form(Responder<CreateElicitationResponse>),
}

impl Requests {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.0.lock().expect("requests lock")
    }

    fn next_id(&self) -> String {
        let mut waiting = self.lock();
        waiting.added += 1;
        waiting.added.to_string()
    }

    fn insert(&self, id: String, request: Open) {
        self.lock().open.insert(id, request);
    }

    fn add(&self, request: Open) -> String {
        let id = self.next_id();
        self.insert(id.clone(), request);
        id
    }

    /// Returns whether the request was still waiting.
    fn answer_permission(&self, id: &str, option: &str) -> Result<bool, Error> {
        let Some(Open::Permission(responder)) =
            self.take(id, |it| matches!(it, Open::Permission(_)))
        else {
            return Ok(false);
        };
        let option = SelectedPermissionOutcome::new(option.to_owned());
        responder.respond(RequestPermissionResponse::new(
            RequestPermissionOutcome::Selected(option),
        ))?;
        Ok(true)
    }

    /// Returns whether the form was still waiting.
    fn answer_form(&self, id: &str, answer: &FormAnswer) -> Result<bool, Error> {
        let Some(Open::Form(responder)) = self.take(id, |it| matches!(it, Open::Form(_))) else {
            return Ok(false);
        };
        responder.respond(translate::form_response(answer))?;
        Ok(true)
    }

    fn take(&self, id: &str, is_kind: impl Fn(&Open) -> bool) -> Option<Open> {
        let mut waiting = self.lock();
        waiting.open.get(id).filter(|open| is_kind(open))?;
        waiting.open.remove(id)
    }

    fn cancel_all(&self) -> Result<(), Error> {
        let open = std::mem::take(&mut self.lock().open);
        for request in open.into_values() {
            match request {
                Open::Permission(responder) => responder.respond(
                    RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled),
                )?,
                Open::Form(responder) => {
                    responder.respond(translate::form_response(&FormAnswer::Cancelled))?;
                }
            }
        }
        Ok(())
    }
}

/// Reads a file, or `limit` of its lines from `line`, which counts from 1.
fn read_text(path: &Path, line: Option<u32>, limit: Option<u32>) -> io::Result<String> {
    let text = fs::read_to_string(path)?;
    if line.is_none() && limit.is_none() {
        return Ok(text);
    }
    let skipped = line.map_or(0, |line| line.saturating_sub(1) as usize);
    let taken = limit.map_or(usize::MAX, |limit| limit as usize);
    Ok(text
        .split_inclusive('\n')
        .skip(skipped)
        .take(taken)
        .collect())
}

fn write_text(path: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All events of a session that gets no commands.
    fn events_of(adapter: AcpAgentConfig) -> Vec<Event> {
        let (_commands, events, session) = open_session(
            adapter,
            "/".into(),
            Start::New {
                role: None,
                model: None,
            },
        );
        futures::executor::block_on(async { futures::join!(session, events.collect()).1 })
    }

    fn only_failure(adapter: AcpAgentConfig) -> Failure {
        match <[Event; 1]>::try_from(events_of(adapter)) {
            Ok([Event::Failed(failure)]) => failure,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_missing_adapter_fails_with_its_command() {
        let failure = only_failure(AcpAgentConfig::new("/nowhere/claude-agent-acp").arg("--flag"));
        assert_eq!(failure.command, "/nowhere/claude-agent-acp --flag");
        assert!(!failure.message.is_empty());
    }

    #[cfg(unix)]
    fn script(source: &str) -> AcpAgentConfig {
        AcpAgentConfig::new("/bin/sh").args(["-c", source])
    }

    /// A fake adapter that answers the `initialize` request, then runs `rest`.
    /// `answer` sends a JSON-RPC result or error for the last request read.
    #[cfg(unix)]
    fn fake_adapter(version: &str, rest: &str) -> AcpAgentConfig {
        script(&format!(
            r#"
            next() {{ read -r line; id=$(printf %s "$line" | sed 's/.*"id":\("[^"]*"\).*/\1/'); }}
            answer() {{ printf '{{"jsonrpc":"2.0","id":%s,%s}}\n' "$id" "$1"; }}
            next
            answer '"result":{{"protocolVersion":1,"agentInfo":{{"name":"fake","version":"{version}"}}}}'
            {rest}
            "#
        ))
    }

    #[cfg(unix)]
    #[test]
    fn an_adapter_that_exits_fails_with_its_stderr() {
        for status in [0, 3] {
            let source = format!("echo 'cannot find node' >&2; exit {status}");
            let failure = only_failure(script(&source));
            assert!(failure.command.starts_with("/bin/sh -c"));
            let shown = failure.to_string();
            assert_eq!(shown.matches("cannot find node").count(), 2, "{shown}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_old_adapter_is_refused() {
        let failure = only_failure(fake_adapter("0.116.9", "next"));
        assert!(failure.message.contains("0.116.9 is too old"), "{failure}");
    }

    #[cfg(unix)]
    #[test]
    fn a_missing_login_is_reported_as_such() {
        let refuse =
            r#"next; answer '"error":{"code":-32000,"message":"Authentication required"}'; next"#;
        assert_eq!(
            events_of(fake_adapter("0.118.1", refuse)),
            [Event::Features(Features::default()), Event::LoginRequired]
        );
    }

    #[cfg(unix)]
    #[test]
    fn lists_the_sessions_of_each_folder() {
        let list = r#"next; answer '"result":{"sessions":[{"sessionId":"a","cwd":"/x","title":"T","updatedAt":"2026-12-19T10:00:00Z"},{"sessionId":"b","cwd":"/x"}]}'; next"#;
        let lists = futures::executor::block_on(list_sessions(
            fake_adapter("0.118.1", list),
            vec!["/x".into()],
        ));
        let History {
            features,
            sessions: lists,
        } = lists.unwrap();
        // This adapter advertises nothing.
        assert_eq!(features, Features::default());
        assert_eq!(lists[0].0, Path::new("/x"));
        let [a, b] = &lists[0].1[..] else {
            panic!("{lists:?}")
        };
        assert_eq!((&*a.id, a.title.as_deref()), ("a", Some("T")));
        assert_eq!(a.updated_at, Some("2026-12-19T10:00:00Z".parse().unwrap()));
        assert_eq!((b.title.as_deref(), b.updated_at), (None, None));

        let failure = futures::executor::block_on(list_sessions(script("exit 4"), vec![]));
        assert!(failure.unwrap_err().to_string().contains("exit 4"));
    }

    #[cfg(unix)]
    #[test]
    fn an_adapter_that_dies_after_opening_fails() {
        // The usage request shows that the client has read the answer.
        let die =
            r#"next; answer '"result":{"sessionId":"s"}'; next; echo 'out of memory' >&2; exit 1"#;
        let events = events_of(fake_adapter("0.118.1", die));
        let [
            Event::Features(_),
            Event::Opened { session_id },
            Event::Options(_),
            Event::Failed(failure),
        ] = &events[..]
        else {
            panic!("{events:?}");
        };
        assert_eq!(session_id, "s");
        assert!(failure.to_string().contains("out of memory"), "{failure}");
    }

    #[test]
    fn reads_whole_files_and_line_ranges() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new/notes.txt");
        write_text(&path, "a\nb\nc").unwrap();
        assert_eq!(read_text(&path, None, None).unwrap(), "a\nb\nc");
        assert_eq!(read_text(&path, Some(2), None).unwrap(), "b\nc");
        assert_eq!(read_text(&path, Some(2), Some(1)).unwrap(), "b\n");
        assert_eq!(read_text(&path, Some(9), None).unwrap(), "");
        assert!(read_text(&folder.path().join("gone"), None, None).is_err());
    }

    /// Runs a session with a fake adapter whose `initialize` answer has
    /// `capabilities`. `react` gets each event and sends commands. Returns the
    /// events, and what the adapter read.
    #[cfg(unix)]
    fn talk(
        capabilities: &str,
        rest: &str,
        start: Start,
        mut react: impl FnMut(&Event, &UnboundedSender<Command>),
    ) -> (Vec<Event>, Vec<serde_json::Value>) {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("log");
        let adapter = script(&format!(
            r#"
            next() {{ read -r line || exit 0; printf '%s\n' "$line" >> {log}; id=$(printf %s "$line" | sed 's/.*"id":\("[^"]*"\).*/\1/'); }}
            say() {{ printf '%s\n' "$1"; }}
            answer() {{ say "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":$1}}"; }}
            next
            answer '{{"protocolVersion":1,"agentCapabilities":{capabilities}}}'
            {rest}
            while next; do :; done
            "#,
            log = log.display(),
        ));
        let (commands, mut events, session) = open_session(adapter, "/work".into(), start);
        let mut seen = Vec::new();
        let mut commands = Some(commands);
        let follow = async {
            while let Some(event) = events.next().await {
                if let Some(commands) = &commands {
                    react(&event, commands);
                }
                let ended = matches!(&event, Event::Chat(Update::TurnEnded(_)) | Event::Title(_));
                seen.push(event);
                if ended {
                    commands = None;
                }
            }
        };
        futures::executor::block_on(async { futures::join!(session, follow) });
        let log = fs::read_to_string(log).unwrap();
        let read = log.lines().map(|line| serde_json::from_str(line).unwrap());
        (seen, read.collect())
    }

    fn new() -> Start {
        Start::New {
            role: None,
            model: None,
        }
    }

    const OPEN: &str = r#"next; answer '{"sessionId":"s"}'; next; "#;

    fn picture() -> Message {
        Message {
            id: None,
            text: "what is this".into(),
            images: vec![domain::image::Image::new(b"GIF89a".to_vec()).unwrap()],
        }
    }

    fn opened(event: &Event) -> bool {
        matches!(event, Event::Opened { .. })
    }

    #[cfg(unix)]
    #[test]
    fn tells_what_it_supports_and_learns_what_the_agent_does() {
        let capabilities = r#"{"loadSession":true,"promptCapabilities":{"image":true},"sessionCapabilities":{"title":{},"fork":{},"delete":{},"resume":{}}}"#;
        let rest = format!("{OPEN} answer 1; next; answer '{{\"stopReason\":\"end_turn\"}}'");
        let (events, read) = talk(capabilities, &rest, new(), |event, commands| {
            if opened(event) {
                commands.unbounded_send(Command::Prompt(picture())).unwrap();
            }
        });
        let all = Features {
            images: true,
            rename: true,
            delete: true,
            fork: true,
            resume: true,
        };
        assert_eq!(events[0], Event::Features(all));

        let client = &read[0]["params"]["clientCapabilities"];
        assert!(client["elicitation"]["form"].is_object());
        assert!(client["elicitation"]["url"].is_null());
        assert!(client["session"]["compaction"].is_object());
        assert!(client["session"]["notices"].is_object());
        assert_eq!(client["_meta"]["terminal_output_delta"], true);
        assert_ne!(client["terminal"], true);

        // The text goes first, then the image.
        let prompt = &read.last().unwrap()["params"]["prompt"];
        assert_eq!(prompt[0]["text"], "what is this");
        assert_eq!(prompt[1]["type"], "image");
        assert_eq!(prompt[1]["mimeType"], "image/gif");
        assert_eq!(prompt[1]["data"], "R0lGODlh");
    }

    #[cfg(unix)]
    #[test]
    fn a_message_during_a_turn_keeps_its_image() {
        // The prompt gets its answer after the steering request.
        let rest = format!(
            r#"{OPEN} answer 1; next; first=$id; next; answer '{{"outcome":"accepted"}}'; id=$first; answer '{{"stopReason":"end_turn"}}'"#
        );
        let (events, read) = talk("{}", &rest, new(), |event, commands| match event {
            Event::Opened { .. } => {
                commands
                    .unbounded_send(Command::Prompt("go".into()))
                    .unwrap();
            }
            Event::Chat(Update::PromptSent(_)) => {
                commands.unbounded_send(Command::Prompt(picture())).unwrap();
            }
            _ => {}
        });
        let steering = read.last().unwrap();
        assert_eq!(steering["method"], "_session/steering");
        assert_eq!(steering["params"]["prompt"][1]["type"], "image");
        assert!(events.contains(&Event::Chat(Update::Queued {
            id: "1".into(),
            message: picture(),
        })));
    }

    #[cfg(unix)]
    const FORMS: &str = r#"
        ask() { say "{\"jsonrpc\":\"2.0\",\"id\":\"f$1\",\"method\":\"elicitation/create\",\"params\":{\"mode\":\"form\",\"sessionId\":\"s\",\"message\":\"Form $1\",\"requestedSchema\":{\"type\":\"object\",\"required\":[\"pick\"],\"properties\":{\"pick\":{\"type\":\"string\",\"title\":\"Pick\",\"oneOf\":[{\"const\":\"a\",\"title\":\"A\",\"description\":\"first\"},{\"const\":\"b\",\"title\":\"B\"}]},\"many\":{\"type\":\"array\",\"items\":{\"type\":\"string\",\"enum\":[\"x\",\"y\"]}},\"count\":{\"type\":\"integer\",\"minimum\":1},\"odd\":{\"type\":\"color\"}}}}}"; }
    "#;

    #[cfg(unix)]
    #[test]
    fn answers_two_forms_on_their_own() {
        use domain::form::{Kind, Value};
        let rest = format!(
            r#"{FORMS} {OPEN} answer 1; next; prompt=$id; ask 1; ask 2; next; next; id=$prompt; answer '{{"stopReason":"end_turn"}}'"#
        );
        let mut forms = Vec::new();
        let (_, read) = talk("{}", &rest, new(), |event, commands| match event {
            Event::Opened { .. } => {
                commands
                    .unbounded_send(Command::Prompt("go".into()))
                    .unwrap();
            }
            Event::Chat(Update::FormRequested(form)) => {
                forms.push(form.clone());
                if let [first, second] = &forms[..] {
                    let values = [
                        ("pick".to_owned(), Value::Text("b".into())),
                        ("many".to_owned(), Value::Many(vec!["x".into()])),
                        ("count".to_owned(), Value::Whole(3)),
                    ];
                    let sent = FormAnswer::Sent(values.into_iter().collect());
                    for (id, answer) in [(&second.id, FormAnswer::Skipped), (&first.id, sent)] {
                        let id = id.clone();
                        commands
                            .unbounded_send(Command::AnswerForm { id, answer })
                            .unwrap();
                    }
                }
            }
            _ => {}
        });
        let fields = &forms[0].fields;
        let pick = fields.iter().find(|field| field.key == "pick").unwrap();
        assert!(pick.required && pick.label() == "Pick");
        let Kind::One { choices, .. } = &pick.kind else {
            panic!("{pick:?}")
        };
        assert_eq!(choices[0].description.as_deref(), Some("first"));
        let odd = fields.iter().find(|field| field.key == "odd").unwrap();
        assert_eq!(odd.kind, Kind::Unsupported);

        let answer = |id: &str| {
            let answer = read
                .iter()
                .find(|line| line["id"] == id && line["method"].is_null());
            answer.unwrap()["result"].clone()
        };
        assert_eq!(answer("f2"), json!({ "action": "decline" }));
        assert_eq!(
            answer("f1"),
            json!({ "action": "accept", "content": { "pick": "b", "many": ["x"], "count": 3 } })
        );
    }

    #[cfg(unix)]
    #[test]
    fn stopping_cancels_an_open_form() {
        let rest = format!(
            r#"{FORMS} {OPEN} answer 1; next; prompt=$id; ask 1; next; next; id=$prompt; answer '{{"stopReason":"cancelled"}}'"#
        );
        let (_, read) = talk("{}", &rest, new(), |event, commands| match event {
            Event::Opened { .. } => {
                commands
                    .unbounded_send(Command::Prompt("go".into()))
                    .unwrap();
            }
            Event::Chat(Update::FormRequested(_)) => {
                commands.unbounded_send(Command::Cancel).unwrap();
            }
            _ => {}
        });
        let answer = read.iter().find(|line| line["id"] == "f1").unwrap();
        assert_eq!(answer["result"], json!({ "action": "cancel" }));
    }

    #[cfg(unix)]
    #[test]
    fn a_fork_is_loaded_for_its_chat_and_a_reconnection_is_not() {
        let role = || Some("Be brief".to_owned());
        let until_open = |event: &Event, commands: &UnboundedSender<Command>| {
            if opened(event) {
                commands
                    .unbounded_send(Command::Rename("N".into()))
                    .unwrap();
            }
        };
        let end = r#"next; answer 1; next; answer '{"title":"N"}'"#;
        let start = Start::Fork {
            session_id: "old".into(),
            role: role(),
        };
        let rest = format!("next; answer '{{\"sessionId\":\"copy\"}}'; next; answer '{{}}'; {end}");
        let (events, read) = talk("{}", &rest, start, until_open);
        let (fork, load) = (&read[1], &read[2]);
        assert_eq!(
            (&fork["method"], &load["method"]),
            (&json!("session/fork"), &json!("session/load"))
        );
        assert_eq!(fork["params"]["sessionId"], "old");
        assert_eq!(load["params"]["sessionId"], "copy");
        for request in [fork, load] {
            assert!(
                request["params"]["systemPrompt"]
                    .to_string()
                    .contains("Be brief")
            );
        }
        assert!(events.contains(&Event::Opened {
            session_id: "copy".into()
        }));
        assert_eq!(events.last(), Some(&Event::Title("N".into())));

        let start = Start::Reconnect {
            session_id: "old".into(),
            role: role(),
        };
        let rest = format!("next; answer '{{}}'; {end}");
        let (events, read) = talk("{}", &rest, start, until_open);
        assert_eq!(read[1]["method"], "session/resume");
        assert!(
            read.iter()
                .all(|request| request["method"] != "session/load")
        );
        assert!(events.contains(&Event::Opened {
            session_id: "old".into()
        }));
    }

    #[cfg(unix)]
    #[test]
    fn renames_and_deletes_in_a_process_of_its_own() {
        use futures::executor::block_on;
        let done = "next; answer '\"result\":{\"title\":\"N\"}'; next";
        let rename = rename_session(fake_adapter("0.118.1", done), "s".into(), "N".into());
        assert_eq!(block_on(rename), Ok(()));
        let done = "next; answer '\"result\":{}'; next";
        let delete = delete_session(fake_adapter("0.118.1", done), "s".into());
        assert_eq!(block_on(delete), Ok(()));
        let refuse = r#"next; answer '"error":{"code":-32603,"message":"disk full"}'; next"#;
        let delete = delete_session(fake_adapter("0.118.1", refuse), "s".into());
        assert!(block_on(delete).unwrap_err().message.contains("disk full"));
    }
}
