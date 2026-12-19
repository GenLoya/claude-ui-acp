//! A running Claude Code session: its chat, and the commands to its adapter.

use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use agent_client_protocol::AcpAgentConfig;
use domain::{
    chat::{Chat, SessionState, TurnEnd, Update},
    options::{OptionKind, SessionOption},
};
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedReceiver, UnboundedSender},
};
use gpui::{AppContext as _, Context, EventEmitter, Task};

use crate::adapters::acp::{Command, Event, Start, open_session};

#[derive(Clone, Debug, PartialEq)]
pub enum SessionEvent {
    Opened { id: String },
    /// These chat entries changed or are new.
    Changed(Range<usize>),
    /// [`Chat::state`] has another value.
    StateChanged,
    /// Something failed that the session survives.
    Notice(String),
    /// The session cannot go on.
    Failed(String),
}

pub struct Session {
    /// `None` until the adapter has opened the session.
    id: Option<String>,
    cwd: PathBuf,
    chat: Chat,
    options: Vec<SessionOption>,
    commands: UnboundedSender<Command>,
    /// Dropping them stops the adapter.
    _tasks: Vec<Task<()>>,
}

impl EventEmitter<SessionEvent> for Session {}

impl Session {
    /// Starts an adapter process with a new session in `cwd`.
    pub fn open(adapter: AcpAgentConfig, cwd: PathBuf, cx: &mut Context<Self>) -> Self {
        let (commands, events, process) = open_session(adapter, cwd.clone(), Start::New { role: None, model: None });
        let mut session = Self::new(cwd, commands, events, cx);
        session._tasks.push(cx.background_spawn(process));
        session
    }

    pub(crate) fn new(
        cwd: PathBuf,
        commands: UnboundedSender<Command>,
        mut events: UnboundedReceiver<Event>,
        cx: &mut Context<Self>,
    ) -> Self {
        let receive = cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                if this.update(cx, |this, cx| this.receive(event, cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            id: None,
            cwd,
            chat: Chat::default(),
            options: Vec::new(),
            commands,
            _tasks: vec![receive],
        }
    }

    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    pub fn chat(&self) -> &Chat {
        &self.chat
    }

    /// Empty until the adapter has sent them.
    pub fn options(&self) -> &[SessionOption] {
        &self.options
    }

    /// Sends a message, which joins the running turn if there is one.
    pub fn prompt(&self, text: String) {
        self.send(Command::Prompt(text));
    }

    /// Answers the permission request `id` with one of its options.
    pub fn answer(&self, id: String, option: String) {
        self.send(Command::Answer { id, option });
    }

    pub fn stop(&self) {
        self.send(Command::Cancel);
    }

    pub fn set_option(&self, option: String, value: String) {
        self.send(Command::SetOption { option, value });
    }

    fn send(&self, command: Command) {
        // It fails only after the adapter ended, which the chat already shows.
        let _ = self.commands.unbounded_send(command);
    }

    fn receive(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Opened { session_id } => {
                self.id = Some(session_id.clone());
                cx.emit(SessionEvent::Opened { id: session_id });
            }
            Event::Chat(update) => self.apply(update, cx),
            Event::Usage(_) | Event::Title(_) => {}
            Event::Options(options) => {
                self.options = options;
                cx.notify();
            }
            Event::Mode(mode) => {
                let option = self.options.iter_mut().find(|option| option.kind == OptionKind::Mode);
                if let Some(option) = option {
                    option.current = mode;
                    cx.notify();
                }
            }
            Event::Notice(message) => cx.emit(SessionEvent::Notice(message)),
            Event::LoginRequired => {
                cx.emit(SessionEvent::Failed("Claude Code needs a login".into()));
            }
            Event::Failed(failure) => {
                let message = failure.to_string();
                if matches!(self.chat.state(), SessionState::Working | SessionState::NeedsYou) {
                    self.apply(Update::TurnEnded(TurnEnd::Failed(message.clone())), cx);
                }
                cx.emit(SessionEvent::Failed(message));
            }
        }
    }

    fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        let state = self.chat.state();
        let changed = self.chat.apply(update);
        cx.emit(SessionEvent::Changed(changed));
        if self.chat.state() != state {
            cx.emit(SessionEvent::StateChanged);
        }
        cx.notify();
    }
}
