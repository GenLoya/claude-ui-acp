//! Runs one Claude Code session over ACP, in its own adapter process.

mod discovery;
mod translate;

use std::{
    collections::{HashMap, VecDeque},
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use agent_client_protocol::{
    AcpAgent, AcpAgentConfig, Agent, Client, Error, ErrorCode, LineDirection, UntypedMessage,
    schema::ProtocolVersion,
    v1::{
        ConnectionTo, Responder,
        schema::{
            CancelNotification, ClientCapabilities, ContentBlock, FileSystemCapabilities,
            Implementation, InitializeRequest, InitializeResponse, NewSessionRequest,
            PromptRequest, ReadTextFileRequest, ReadTextFileResponse, RequestPermissionOutcome,
            RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
            SessionId, WriteTextFileRequest, WriteTextFileResponse,
        },
    },
};
use domain::{chat::Update, usage::UsageWindow};
use futures::{
    FutureExt as _, StreamExt as _,
    channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
};
use serde_json::json;

pub use discovery::adapter_command;

/// The oldest adapter whose extensions the translation was checked with.
const MIN_ADAPTER: [u32; 3] = [0, 117, 0];

/// How many of the adapter's last stderr lines an error shows.
const STDERR_LINES: usize = 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Prompt(String),
    /// Stops the running turn.
    Cancel,
    /// Answers the permission request `id`.
    Answer { id: String, option: String },
    RefreshUsage,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Opened { session_id: String },
    Chat(Update),
    Usage(Vec<UsageWindow>),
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

/// Opens a new session in `cwd`.
///
/// The returned future runs the session: spawn it on an executor. It ends when
/// the command sender is dropped or after [`Event::Failed`]. Ending or dropping
/// it stops the adapter process.
pub fn open_session(
    adapter: AcpAgentConfig,
    cwd: PathBuf,
) -> (UnboundedSender<Command>, UnboundedReceiver<Event>, impl Future<Output = ()> + Send) {
    let (command_sender, commands) = unbounded();
    let (event_sender, events) = unbounded();
    (command_sender, events, run(adapter, cwd, commands, Events(event_sender)))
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

async fn run(
    adapter: AcpAgentConfig,
    cwd: PathBuf,
    commands: UnboundedReceiver<Command>,
    events: Events,
) {
    let command = discovery::command_line(&adapter);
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
    let permissions = Permissions::default();

    let result = Client
        .v1()
        .name("claude-ui")
        .on_receive_request(
            {
                let (permissions, events) = (permissions.clone(), events.clone());
                async move |request: RequestPermissionRequest, responder, _cx| {
                    let id = permissions.add(responder);
                    events.chat(translate::permission_request(id, request));
                    Ok(())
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
                serve(cx, cwd, commands, permissions, events).await
            }
        })
        .await;

    match result {
        Ok(()) => {}
        Err(error) if error.code == ErrorCode::AUTH_REQUIRED => events.send(Event::LoginRequired),
        Err(error) => {
            let message = error.to_string();
            let mut stderr = Vec::from(std::mem::take(&mut *stderr.lock().expect("stderr lock")));
            // A nonzero exit already has its stderr in the message.
            stderr.retain(|line| !message.contains(line.trim()));
            events.send(Event::Failed(Failure { command, message, stderr: stderr.join("\n") }));
        }
    }
}

/// Opens the session, then carries out commands until their sender is dropped.
async fn serve(
    cx: ConnectionTo<Agent>,
    cwd: PathBuf,
    mut commands: UnboundedReceiver<Command>,
    permissions: Permissions,
    events: Events,
) -> Result<(), Error> {
    let files = FileSystemCapabilities::new().read_text_file(true).write_text_file(true);
    let initialized = cx
        .send_request(
            InitializeRequest::new(ProtocolVersion::V1)
                .client_capabilities(ClientCapabilities::new().fs(files))
                .client_info(Implementation::new("claude-ui", env!("CARGO_PKG_VERSION"))),
        )
        .block_task()
        .await?;
    check_version(&initialized)?;

    let session = cx.send_request(NewSessionRequest::new(cwd)).block_task().await?.session_id;
    events.send(Event::Opened { session_id: session.to_string() });
    refresh_usage(&cx, &events)?;

    loop {
        let command = futures::select_biased! {
            command = commands.next() => command,
            () = cx.incoming_closed().fuse() => {
                return Err(Error::internal_error().data("the adapter closed the connection"));
            }
        };
        match command {
            None => return Ok(()),
            Some(Command::Prompt(text)) => prompt(&cx, &session, text, &permissions, &events)?,
            Some(Command::Cancel) => {
                cx.send_notification(CancelNotification::new(session.clone()))?;
                // ACP requires an answer to every request that the cancel leaves open.
                permissions.cancel_all()?;
            }
            Some(Command::Answer { id, option }) => {
                if permissions.answer(&id, &option)? {
                    events.chat(Update::PermissionAnswered { id, option });
                }
            }
            Some(Command::RefreshUsage) => refresh_usage(&cx, &events)?,
        }
    }
}

fn prompt(
    cx: &ConnectionTo<Agent>,
    session: &SessionId,
    text: String,
    permissions: &Permissions,
    events: &Events,
) -> Result<(), Error> {
    events.chat(Update::PromptSent(text.clone()));
    let (permissions, events) = (permissions.clone(), events.clone());
    // The callback runs in the order of the messages, so after the turn's last update.
    cx.send_request(PromptRequest::new(session.clone(), vec![ContentBlock::from(text)]))
        .on_receiving_result(async move |result| {
            permissions.cancel_all()?;
            events.chat(Update::TurnEnded(translate::turn_end(&result)));
            if result.is_err_and(|error| error.code == ErrorCode::AUTH_REQUIRED) {
                events.send(Event::LoginRequired);
            }
            Ok(())
        })
}

fn refresh_usage(cx: &ConnectionTo<Agent>, events: &Events) -> Result<(), Error> {
    let events = events.clone();
    cx.send_request(UntypedMessage::new("quota/status", json!({}))?).on_receiving_result(
        async move |result| {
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
        },
    )
}

fn check_version(initialized: &InitializeResponse) -> Result<(), Error> {
    let Some(info) = &initialized.agent_info else { return Ok(()) };
    let mut parts = info.version.split(['.', '-', '+']).map_while(|part| part.parse().ok());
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

/// The permission requests that wait for the user.
#[derive(Clone, Default)]
struct Permissions(Arc<Mutex<Waiting>>);

#[derive(Default)]
struct Waiting {
    added: u64,
    responders: HashMap<String, Responder<RequestPermissionResponse>>,
}

impl Permissions {
    fn add(&self, responder: Responder<RequestPermissionResponse>) -> String {
        let mut waiting = self.0.lock().expect("permissions lock");
        waiting.added += 1;
        let id = waiting.added.to_string();
        waiting.responders.insert(id.clone(), responder);
        id
    }

    /// Returns whether the request was still waiting.
    fn answer(&self, id: &str, option: &str) -> Result<bool, Error> {
        let responder = self.0.lock().expect("permissions lock").responders.remove(id);
        let Some(responder) = responder else { return Ok(false) };
        let option = SelectedPermissionOutcome::new(option.to_owned());
        responder
            .respond(RequestPermissionResponse::new(RequestPermissionOutcome::Selected(option)))?;
        Ok(true)
    }

    fn cancel_all(&self) -> Result<(), Error> {
        let responders =
            std::mem::take(&mut self.0.lock().expect("permissions lock").responders);
        for responder in responders.into_values() {
            responder
                .respond(RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled))?;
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
    Ok(text.split_inclusive('\n').skip(skipped).take(taken).collect())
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
        let (_commands, events, session) = open_session(adapter, "/".into());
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
        let refuse = r#"next; answer '"error":{"code":-32000,"message":"Authentication required"}'; next"#;
        assert_eq!(events_of(fake_adapter("0.118.1", refuse)), [Event::LoginRequired]);
    }

    #[cfg(unix)]
    #[test]
    fn an_adapter_that_dies_after_opening_fails() {
        // The usage request shows that the client has read the answer.
        let die = r#"next; answer '"result":{"sessionId":"s"}'; next; echo 'out of memory' >&2; exit 1"#;
        let events = events_of(fake_adapter("0.118.1", die));
        let [Event::Opened { session_id }, Event::Failed(failure)] = &events[..] else {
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
}
