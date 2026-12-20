//! A running Claude Code session: its chat, and the commands to its adapter.

use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use agent_client_protocol::AcpAgentConfig;
use chrono::{DateTime, Utc};
use domain::{
    chat::{Chat, Entry, SessionState, TurnEnd, Update},
    options::{OptionKind, SessionOption},
    usage::UsageWindow,
};
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedReceiver, UnboundedSender},
};
use gpui::{AppContext as _, Context, EventEmitter, Task};

use crate::adapters::acp::{Command, Event, Failure, Start, open_session};

#[derive(Clone, Debug, PartialEq)]
pub enum SessionEvent {
    Opened {
        id: String,
    },
    /// These chat entries changed or are new.
    Changed(Range<usize>),
    /// [`Chat::state`] has another value.
    StateChanged,
    /// [`Session::title`] has another value.
    TitleChanged,
    /// [`Session::phase`] is no longer [`Phase::Open`] or will never be.
    Broken,
    Usage(Vec<UsageWindow>),
    /// Something failed that the session survives.
    Notice(String),
}

/// Whether the session can be used.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Opening,
    Open,
    LoginRequired,
    Failed(Failure),
}

pub struct Session {
    /// `None` until the adapter has opened the session.
    id: Option<String>,
    cwd: PathBuf,
    phase: Phase,
    chat: Chat,
    title: Option<String>,
    /// When the chat last changed in this run of the app.
    last_activity: Option<DateTime<Utc>>,
    options: Vec<SessionOption>,
    commands: UnboundedSender<Command>,
    /// Dropping them stops the adapter.
    _tasks: Vec<Task<()>>,
}

impl EventEmitter<SessionEvent> for Session {}

impl Session {
    /// Starts an adapter process with a session in `cwd`.
    pub fn open(
        adapter: AcpAgentConfig,
        cwd: PathBuf,
        start: Start,
        cx: &mut Context<Self>,
    ) -> Self {
        let (commands, events, process) = open_session(adapter, cwd.clone(), start);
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
            phase: Phase::Opening,
            chat: Chat::default(),
            title: None,
            last_activity: None,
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

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// The title that Claude Code gave the session in this run of the app.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// The first line of the first message, for a session without a title.
    pub fn first_message(&self) -> Option<&str> {
        self.chat.entries().iter().find_map(|entry| match entry {
            Entry::User(message) => message.text.trim().lines().next(),
            _ => None,
        })
    }

    pub fn last_activity(&self) -> Option<DateTime<Utc>> {
        self.last_activity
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

    pub fn refresh_usage(&self) {
        self.send(Command::RefreshUsage);
    }

    fn send(&self, command: Command) {
        // It fails only after the adapter ended, which the chat already shows.
        let _ = self.commands.unbounded_send(command);
    }

    fn receive(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Opened { session_id } => {
                self.id = Some(session_id.clone());
                self.phase = Phase::Open;
                cx.emit(SessionEvent::Opened { id: session_id });
                cx.notify();
            }
            Event::Chat(update) => self.apply(update, cx),
            Event::Usage(windows) => cx.emit(SessionEvent::Usage(windows)),
            Event::Title(title) => {
                self.title = Some(title).filter(|title| !title.trim().is_empty());
                cx.emit(SessionEvent::TitleChanged);
                cx.notify();
            }
            Event::Options(options) => {
                self.options = options;
                cx.notify();
            }
            Event::Mode(mode) => {
                let option = self
                    .options
                    .iter_mut()
                    .find(|option| option.kind == OptionKind::Mode);
                if let Some(option) = option {
                    option.current = mode;
                    cx.notify();
                }
            }
            Event::Notice(message) => cx.emit(SessionEvent::Notice(message)),
            Event::LoginRequired => self.break_off(Phase::LoginRequired, cx),
            Event::Failed(failure) => {
                if matches!(
                    self.chat.state(),
                    SessionState::Working | SessionState::NeedsYou
                ) {
                    let reason = failure.message.clone();
                    self.apply(Update::TurnEnded(TurnEnd::Failed(reason)), cx);
                }
                self.break_off(Phase::Failed(failure), cx);
            }
        }
    }

    fn break_off(&mut self, phase: Phase, cx: &mut Context<Self>) {
        self.phase = phase;
        cx.emit(SessionEvent::Broken);
        cx.notify();
    }

    fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        let state = self.chat.state();
        let changed = self.chat.apply(update);
        // Until the session is open, these are its past.
        if self.phase == Phase::Open {
            self.last_activity = Some(Utc::now());
        }
        cx.emit(SessionEvent::Changed(changed));
        if self.chat.state() != state {
            cx.emit(SessionEvent::StateChanged);
        }
        cx.notify();
    }
}
