//! A running Claude Code session: its chat, and the commands to its adapter.

use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use agent_client_protocol::AcpAgentConfig;
use chrono::{DateTime, Utc};
use domain::{
    chat::{Chat, Entry, Message, SessionState, TurnEnd, Update},
    command::SlashCommand,
    form::FormAnswer,
    options::{OptionKind, SessionOption},
    usage::{ContextUse, UsageWindow},
};
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
};
use gpui::{AppContext as _, Context, EventEmitter, Task};

use crate::adapters::acp::{AgentNotice, Command, Event, Failure, Features, Start, open_session};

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
    features: Features,
    slash_commands: Vec<SlashCommand>,
    context: Option<ContextUse>,
    /// What the agent told and the user has not dismissed.
    notices: Vec<AgentNotice>,
    commands: UnboundedSender<Command>,
    _receive: Task<()>,
    /// The adapter, which ends when this is dropped. Tests have none.
    process: Option<Task<()>>,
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
        session.process = Some(cx.background_spawn(process));
        session
    }

    pub(crate) fn new(
        cwd: PathBuf,
        commands: UnboundedSender<Command>,
        events: UnboundedReceiver<Event>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            id: None,
            cwd,
            phase: Phase::Opening,
            chat: Chat::default(),
            title: None,
            last_activity: None,
            options: Vec::new(),
            features: Features::default(),
            slash_commands: Vec::new(),
            context: None,
            notices: Vec::new(),
            commands,
            _receive: Self::follow(events, cx),
            process: None,
        }
    }

    fn follow(mut events: UnboundedReceiver<Event>, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                if this.update(cx, |this, cx| this.receive(event, cx)).is_err() {
                    break;
                }
            }
        })
    }

    /// Starts another adapter process for this session, and keeps its chat.
    pub fn reconnect(&mut self, adapter: AcpAgentConfig, start: Start, cx: &mut Context<Self>) {
        let (commands, events, process) = open_session(adapter, self.cwd.clone(), start);
        self.attach(commands, events, cx);
        self.process = Some(cx.background_spawn(process));
    }

    /// Takes another connection in place of the broken one.
    pub(crate) fn attach(
        &mut self,
        commands: UnboundedSender<Command>,
        events: UnboundedReceiver<Event>,
        cx: &mut Context<Self>,
    ) {
        self.commands = commands;
        self._receive = Self::follow(events, cx);
        self.process = None;
        self.phase = Phase::Opening;
        cx.notify();
    }

    /// Ends the adapter. The task is done once it has ended.
    pub fn shut_down(&mut self) -> Task<()> {
        // Without a sender, the adapter has no more work.
        self.commands = unbounded().0;
        self.process.take().unwrap_or_else(|| Task::ready(()))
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

    /// None until the adapter has started.
    pub fn features(&self) -> Features {
        self.features
    }

    /// Empty until the adapter has sent them.
    pub fn slash_commands(&self) -> &[SlashCommand] {
        &self.slash_commands
    }

    /// `None` until the agent has told it.
    pub fn context(&self) -> Option<ContextUse> {
        self.context
    }

    pub fn notices(&self) -> &[AgentNotice] {
        &self.notices
    }

    pub fn dismiss_notice(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.notices.len() {
            self.notices.remove(index);
            cx.notify();
        }
    }

    /// Sends a message, which joins the running turn if there is one.
    pub fn prompt(&self, message: impl Into<Message>) {
        self.send(Command::Prompt(message.into()));
    }

    pub fn answer_form(&self, id: String, answer: FormAnswer) {
        self.send(Command::AnswerForm { id, answer });
    }

    pub fn rename(&self, title: String) {
        self.send(Command::Rename(title));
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
            Event::Features(features) => {
                self.features = features;
                cx.notify();
            }
            Event::Commands(commands) => {
                self.slash_commands = commands;
                cx.notify();
            }
            Event::Context(context) => {
                self.context = Some(context);
                cx.notify();
            }
            Event::AgentNotice(notice) => {
                self.notices.push(notice);
                cx.notify();
            }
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
                let queued: Vec<_> = self.chat.queued().iter().map(|it| it.id.clone()).collect();
                for id in queued {
                    let reason = failure.message.clone();
                    self.apply(Update::QueuedRefused { id, reason }, cx);
                }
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
