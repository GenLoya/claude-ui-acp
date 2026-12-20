//! A session's chat: its entries and state, built by [`Chat::apply`] from updates.

use std::{ops::Range, path::PathBuf};

use crate::{
    form::{Form, FormAnswer},
    image::Image,
    terminal::Output,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionState {
    #[default]
    Idle,
    Working,
    /// A permission request or a form waits for the user.
    NeedsYou,
    Done,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chat {
    entries: Vec<Entry>,
    queued: Vec<Queued>,
    state: SessionState,
}

/// A message sent during a turn, which the agent has not accepted yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Queued {
    pub id: String,
    pub message: Message,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    User(Message),
    Agent(Message),
    Thought(Message),
    Tool(ToolCall),
    Plan(Vec<PlanStep>),
    Permission(Permission),
    Form(Form),
    Compaction(Compaction),
    /// The user stopped the turn.
    Cancelled,
    Error(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub id: Option<String>,
    pub text: String,
    pub images: Vec<Image>,
}

impl From<String> for Message {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}

impl From<&str> for Message {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

/// The agent makes room in its context.
#[derive(Clone, Debug, PartialEq)]
pub struct Compaction {
    pub id: String,
    pub status: CompactionStatus,
    /// What the agent keeps of the conversation.
    pub summary: String,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactionStatus {
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub title: String,
    pub kind: ToolKind,
    pub status: ToolStatus,
    pub content: Vec<ToolContent>,
    /// What the command of the call printed.
    pub output: Option<Output>,
    /// The files the call works on.
    pub locations: Vec<PathBuf>,
    /// The agent type, when this call launches a subagent. The call's title is
    /// then the subagent's description, and its status the subagent's state.
    pub subagent: Option<String>,
    /// The call that launched the subagent that made this call.
    pub parent: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    #[default]
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolStatus {
    #[default]
    Pending,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl ToolStatus {
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToolContent {
    Text(String),
    /// `old` is `None` for a new file.
    Diff {
        path: PathBuf,
        old: Option<String>,
        new: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum OutputUpdate {
    Append(String),
    /// The whole output until now.
    Replace(String),
}

/// New values for a tool call. `None` keeps the current value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolUpdate {
    pub id: String,
    pub title: Option<String>,
    pub kind: Option<ToolKind>,
    pub status: Option<ToolStatus>,
    pub content: Option<Vec<ToolContent>>,
    pub output: Option<OutputUpdate>,
    pub exit_code: Option<i32>,
    pub locations: Option<Vec<PathBuf>>,
    pub subagent: Option<String>,
    pub parent: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanStep {
    pub text: String,
    pub status: PlanStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanStatus {
    Pending,
    Running,
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Permission {
    pub id: String,
    /// The tool call that needs the permission.
    pub tool_id: String,
    pub options: Vec<PermissionOption>,
    pub answer: Answer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PermissionOption {
    pub id: String,
    pub name: String,
    pub allows: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Waiting,
    /// The id of the chosen option.
    Chosen(String),
    Cancelled,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    /// The app sent a prompt, which starts a turn.
    PromptSent(Message),
    /// The user sent a message during a turn.
    Queued {
        id: String,
        message: Message,
    },
    /// The agent took the queued message, in this turn or in a new one.
    QueuedAccepted {
        id: String,
    },
    QueuedRefused {
        id: String,
        reason: String,
    },
    /// A part of a user message, when a past session is loaded.
    UserChunk(Message),
    AgentChunk(Message),
    ThoughtChunk(Message),
    /// Creates the tool call or changes the one with the same id.
    Tool(ToolUpdate),
    /// Replaces the plan of the turn.
    Plan(Vec<PlanStep>),
    PermissionRequested {
        id: String,
        tool: ToolUpdate,
        options: Vec<PermissionOption>,
    },
    PermissionAnswered {
        id: String,
        option: String,
    },
    FormRequested(Form),
    FormAnswered {
        id: String,
        answer: FormAnswer,
    },
    /// Creates the compaction or changes the one with the same id.
    Compaction {
        id: String,
        status: CompactionStatus,
        summary: Option<String>,
        error: Option<String>,
    },
    /// The next piece of a compaction's summary.
    CompactionSummary {
        id: String,
        text: String,
    },
    TurnEnded(TurnEnd),
}

#[derive(Clone, Debug, PartialEq)]
pub enum TurnEnd {
    Done,
    Cancelled,
    /// The turn or its session broke off, with the reason.
    Failed(String),
}

impl Chat {
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn queued(&self) -> &[Queued] {
        &self.queued
    }

    pub fn state(&self) -> SessionState {
        self.state
    }

    pub fn tool(&self, id: &str) -> Option<&ToolCall> {
        self.entries.iter().find_map(|entry| match entry {
            Entry::Tool(tool) if tool.id == id => Some(tool),
            _ => None,
        })
    }

    /// The tool call that launched the subagent which made the call at `index`.
    pub fn parent(&self, index: usize) -> Option<usize> {
        let Some(Entry::Tool(tool)) = self.entries.get(index) else {
            return None;
        };
        let parent = tool.parent.as_deref()?;
        self.entries
            .iter()
            .position(|entry| matches!(entry, Entry::Tool(tool) if tool.id == parent))
    }

    /// The calls that the subagent launched by the call `id` made.
    pub fn children<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a ToolCall> {
        self.entries.iter().filter_map(move |entry| match entry {
            Entry::Tool(tool) if tool.parent.as_deref() == Some(id) => Some(tool),
            _ => None,
        })
    }

    pub fn running_subagents(&self) -> usize {
        let running = |entry: &&Entry| matches!(entry, Entry::Tool(tool) if tool.subagent.is_some() && !tool.status.is_finished());
        self.entries.iter().filter(running).count()
    }

    /// The last thing that Claude said.
    pub fn last_agent_text(&self) -> Option<&str> {
        self.entries.iter().rev().find_map(|entry| match entry {
            Entry::Agent(message) => Some(message.text.trim()).filter(|text| !text.is_empty()),
            _ => None,
        })
    }

    /// Returns the entries that may have changed, including new ones at the end.
    pub fn apply(&mut self, update: Update) -> Range<usize> {
        let first = match &update {
            Update::Tool(tool) | Update::PermissionRequested { tool, .. } => self
                .entries
                .iter()
                .position(|entry| matches!(entry, Entry::Tool(known) if known.id == tool.id)),
            Update::Plan(_) => self.plan_index(),
            Update::PermissionAnswered { id, .. } => self.entries.iter().position(
                |entry| matches!(entry, Entry::Permission(permission) if permission.id == *id),
            ),
            Update::FormAnswered { id, .. } => self
                .entries
                .iter()
                .position(|entry| matches!(entry, Entry::Form(form) if form.id == *id)),
            Update::Compaction { id, .. } | Update::CompactionSummary { id, .. } => self
                .entries
                .iter()
                .position(|entry| matches!(entry, Entry::Compaction(known) if known.id == *id)),
            Update::TurnEnded(_) => Some(0),
            Update::UserChunk(_) | Update::AgentChunk(_) | Update::ThoughtChunk(_) => {
                self.entries.len().checked_sub(1)
            }
            Update::PromptSent(_)
            | Update::FormRequested(_)
            | Update::Queued { .. }
            | Update::QueuedAccepted { .. }
            | Update::QueuedRefused { .. } => None,
        };
        let first = first.unwrap_or(self.entries.len());
        match update {
            Update::PromptSent(message) => {
                self.entries.push(Entry::User(message));
                self.state = SessionState::Working;
            }
            Update::Queued { id, message } => self.queued.push(Queued { id, message }),
            Update::QueuedAccepted { id } => {
                self.unqueue(&id);
                if self.state != SessionState::NeedsYou {
                    self.state = SessionState::Working;
                }
            }
            Update::QueuedRefused { id, reason } => {
                self.unqueue(&id);
                self.entries.push(Entry::Error(format!(
                    "The message was not delivered: {reason}"
                )));
            }
            Update::UserChunk(chunk) => match self.entries.last_mut() {
                Some(Entry::User(message)) if message.continues_with(&chunk) => {
                    message.text += &chunk.text;
                    message.images.extend(chunk.images);
                }
                _ => self.entries.push(Entry::User(chunk)),
            },
            Update::AgentChunk(chunk) => match self.entries.last_mut() {
                Some(Entry::Agent(message)) if message.continues_with(&chunk) => {
                    message.text += &chunk.text;
                }
                _ => self.entries.push(Entry::Agent(chunk)),
            },
            Update::ThoughtChunk(chunk) => match self.entries.last_mut() {
                Some(Entry::Thought(message)) if message.continues_with(&chunk) => {
                    message.text += &chunk.text;
                }
                _ => self.entries.push(Entry::Thought(chunk)),
            },
            Update::Tool(update) => self.update_tool(update),
            Update::Plan(steps) => self.set_plan(steps),
            Update::PermissionRequested { id, tool, options } => {
                let tool_id = tool.id.clone();
                self.update_tool(tool);
                let answer = Answer::Waiting;
                self.entries.push(Entry::Permission(Permission {
                    id,
                    tool_id,
                    options,
                    answer,
                }));
                self.state = SessionState::NeedsYou;
            }
            Update::PermissionAnswered { id, option } => self.answer(&id, option),
            Update::FormRequested(form) => {
                self.entries.push(Entry::Form(form));
                self.state = SessionState::NeedsYou;
            }
            Update::FormAnswered { id, answer } => self.answer_form(&id, answer),
            Update::Compaction {
                id,
                status,
                summary,
                error,
            } => {
                let known = self.compaction(id);
                known.status = status;
                known.error = error.or(known.error.take());
                if let Some(summary) = summary {
                    known.summary = summary;
                }
            }
            Update::CompactionSummary { id, text } => self.compaction(id).summary += &text,
            Update::TurnEnded(end) => self.end_turn(end),
        }
        first..self.entries.len()
    }

    /// Moves a queued message to the entries.
    fn unqueue(&mut self, id: &str) {
        if let Some(index) = self.queued.iter().position(|queued| queued.id == id) {
            let message = self.queued.remove(index).message;
            self.entries.push(Entry::User(message));
        }
    }

    fn update_tool(&mut self, update: ToolUpdate) {
        let known = self.entries.iter_mut().find_map(|entry| match entry {
            Entry::Tool(tool) if tool.id == update.id => Some(tool),
            _ => None,
        });
        if let Some(tool) = known {
            tool.update(update);
            return;
        }
        let mut tool = ToolCall {
            id: update.id.clone(),
            title: String::new(),
            kind: ToolKind::default(),
            status: ToolStatus::default(),
            content: Vec::new(),
            output: None,
            locations: Vec::new(),
            subagent: None,
            parent: None,
        };
        tool.update(update);
        self.entries.push(Entry::Tool(tool));
    }

    fn set_plan(&mut self, steps: Vec<PlanStep>) {
        match self.plan_index() {
            Some(index) => self.entries[index] = Entry::Plan(steps),
            None => self.entries.push(Entry::Plan(steps)),
        }
    }

    /// The plan of the current turn.
    fn plan_index(&self) -> Option<usize> {
        let turn = self
            .entries
            .iter()
            .rposition(|entry| matches!(entry, Entry::User(_)));
        let turn = turn.unwrap_or(0);
        let plan = self.entries[turn..]
            .iter()
            .position(|entry| matches!(entry, Entry::Plan(_)));
        plan.map(|index| turn + index)
    }

    fn answer(&mut self, id: &str, option: String) {
        for permission in self.waiting_permissions() {
            if permission.id == id {
                permission.answer = Answer::Chosen(option.clone());
            }
        }
        self.resume_if_answered();
    }

    fn answer_form(&mut self, id: &str, answer: FormAnswer) {
        for form in self.waiting_forms() {
            if form.id == id {
                form.answer = answer.clone();
            }
        }
        self.resume_if_answered();
    }

    fn resume_if_answered(&mut self) {
        let waits =
            self.waiting_permissions().next().is_some() || self.waiting_forms().next().is_some();
        if self.state == SessionState::NeedsYou && !waits {
            self.state = SessionState::Working;
        }
    }

    /// The compaction `id`, which is added if it is new.
    fn compaction(&mut self, id: String) -> &mut Compaction {
        let known = self
            .entries
            .iter()
            .position(|entry| matches!(entry, Entry::Compaction(known) if known.id == id));
        let index = known.unwrap_or_else(|| {
            self.entries.push(Entry::Compaction(Compaction {
                id,
                status: CompactionStatus::Running,
                summary: String::new(),
                error: None,
            }));
            self.entries.len() - 1
        });
        match &mut self.entries[index] {
            Entry::Compaction(compaction) => compaction,
            _ => unreachable!("the index is that of a compaction"),
        }
    }

    fn end_turn(&mut self, end: TurnEnd) {
        // Nothing can answer these any more.
        for permission in self.waiting_permissions() {
            permission.answer = Answer::Cancelled;
        }
        for form in self.waiting_forms() {
            form.answer = FormAnswer::Cancelled;
        }
        if end != TurnEnd::Done {
            for entry in &mut self.entries {
                match entry {
                    Entry::Tool(tool) if !tool.status.is_finished() => {
                        tool.status = ToolStatus::Cancelled;
                    }
                    Entry::Compaction(compaction)
                        if compaction.status == CompactionStatus::Running =>
                    {
                        compaction.status = CompactionStatus::Cancelled;
                    }
                    _ => {}
                }
            }
        }
        self.state = match end {
            TurnEnd::Done => SessionState::Done,
            TurnEnd::Cancelled => {
                self.entries.push(Entry::Cancelled);
                SessionState::Idle
            }
            TurnEnd::Failed(reason) => {
                self.entries.push(Entry::Error(reason));
                SessionState::Failed
            }
        };
    }

    fn waiting_permissions(&mut self) -> impl Iterator<Item = &mut Permission> {
        self.entries.iter_mut().filter_map(|entry| match entry {
            Entry::Permission(permission) if permission.answer == Answer::Waiting => {
                Some(permission)
            }
            _ => None,
        })
    }

    fn waiting_forms(&mut self) -> impl Iterator<Item = &mut Form> {
        self.entries.iter_mut().filter_map(|entry| match entry {
            Entry::Form(form) if form.answer == FormAnswer::Waiting => Some(form),
            _ => None,
        })
    }
}

impl Message {
    /// Whether `chunk` belongs to this message. A chunk without an id continues any message.
    fn continues_with(&self, chunk: &Message) -> bool {
        chunk.id.is_none() || self.id == chunk.id
    }
}

impl ToolCall {
    fn update(&mut self, update: ToolUpdate) {
        let ToolUpdate {
            id: _,
            title,
            kind,
            status,
            content,
            output,
            exit_code,
            locations,
            subagent,
            parent,
        } = update;
        if output.is_some() || exit_code.is_some() {
            let known = self.output.get_or_insert_default();
            match output {
                Some(OutputUpdate::Append(text)) => known.push(&text),
                Some(OutputUpdate::Replace(text)) => {
                    *known = Output::default();
                    known.push(&text);
                }
                None => {}
            }
            known.exit_code = exit_code.or(known.exit_code);
        }
        if let Some(title) = title {
            self.title = title;
        }
        if let Some(kind) = kind {
            self.kind = kind;
        }
        if let Some(status) = status {
            self.status = status;
        }
        if let Some(content) = content {
            self.content = content;
        }
        if let Some(locations) = locations {
            self.locations = locations;
        }
        if subagent.is_some() {
            self.subagent = subagent;
        }
        if parent.is_some() {
            self.parent = parent;
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn message(id: &str, text: &str) -> Message {
        Message {
            id: Some(id.into()),
            text: text.into(),
            ..Message::default()
        }
    }

    fn tool(id: &str, status: ToolStatus) -> ToolUpdate {
        ToolUpdate {
            id: id.into(),
            status: Some(status),
            ..ToolUpdate::default()
        }
    }

    fn request(id: &str, tool_id: &str) -> Update {
        Update::PermissionRequested {
            id: id.into(),
            tool: ToolUpdate {
                title: Some("cargo test".into()),
                kind: Some(ToolKind::Execute),
                ..tool(tool_id, ToolStatus::Pending)
            },
            options: vec![PermissionOption {
                id: "allow".into(),
                name: "Allow".into(),
                allows: true,
            }],
        }
    }

    fn chat(updates: impl IntoIterator<Item = Update>) -> Chat {
        let mut chat = Chat::default();
        for update in updates {
            let before = chat.clone();
            let changed = chat.apply(update);
            // Nothing outside the returned range changed.
            assert_eq!(
                before.entries[..changed.start],
                chat.entries[..changed.start]
            );
            assert_eq!(changed.end, chat.entries.len());
        }
        chat
    }

    /// The updates in a transcript recorded by the `acp_spike` example. The app
    /// has its own complete translation, in its ACP adapter.
    fn recorded(transcript: &str) -> Vec<Update> {
        let updates = transcript.lines().filter_map(|line| {
            let message = &serde_json::from_str::<Value>(line).unwrap()["message"];
            if message["method"] == "session/prompt" {
                let text = message["params"]["prompt"][0]["text"].as_str()?;
                return Some(Update::PromptSent(text.into()));
            }
            if message["result"]["stopReason"] == "end_turn" {
                return Some(Update::TurnEnded(TurnEnd::Done));
            }
            let update = &message["params"]["update"];
            let chunk = || Message {
                id: update["messageId"].as_str().map(Into::into),
                text: update["content"]["text"].as_str().unwrap().into(),
                ..Message::default()
            };
            match update["sessionUpdate"].as_str()? {
                "agent_message_chunk" => Some(Update::AgentChunk(chunk())),
                _ => None,
            }
        });
        updates.collect()
    }

    #[test]
    fn replays_the_recorded_turn() {
        let mut updates = recorded(include_str!("../../app/tests/fixtures/acp/say_hi.jsonl"));
        assert_eq!(updates.pop(), Some(Update::TurnEnded(TurnEnd::Done)));

        let mut chat = chat(updates);
        assert_eq!(chat.state(), SessionState::Working);
        chat.apply(Update::TurnEnded(TurnEnd::Done));

        assert_eq!(chat.state(), SessionState::Done);
        assert_eq!(
            chat.entries(),
            [
                Entry::User(Message {
                    id: None,
                    text: "say hi".into(),
                    ..Message::default()
                }),
                Entry::Agent(message("message-1", "Hi! What can I help you with today?")),
            ]
        );
    }

    #[test]
    fn chunks_join_only_their_own_message() {
        let chat = chat([
            Update::UserChunk(message("u", "fix ")),
            Update::UserChunk(message("u", "it")),
            Update::ThoughtChunk(message("a", "hm")),
            Update::ThoughtChunk(Message {
                id: None,
                text: "m".into(),
                ..Message::default()
            }),
            Update::AgentChunk(message("a", "one")),
            Update::AgentChunk(message("b", "two")),
            Update::Tool(tool("t", ToolStatus::Running)),
            Update::AgentChunk(message("b", "three")),
        ]);
        let [user, thought, one, two, Entry::Tool(_), three] = chat.entries() else {
            panic!("{:?}", chat.entries());
        };
        assert_eq!(*user, Entry::User(message("u", "fix it")));
        assert_eq!(*thought, Entry::Thought(message("a", "hmm")));
        assert_eq!(*one, Entry::Agent(message("a", "one")));
        assert_eq!(*two, Entry::Agent(message("b", "two")));
        assert_eq!(*three, Entry::Agent(message("b", "three")));
        // Loading history does not start a turn.
        assert_eq!(chat.state(), SessionState::Idle);
    }

    #[test]
    fn tool_updates_change_only_the_fields_they_carry() {
        let diff = ToolContent::Diff {
            path: "/work/a.rs".into(),
            old: Some("old".into()),
            new: "new".into(),
        };
        let chat = chat([
            Update::PromptSent("edit".into()),
            Update::Tool(ToolUpdate {
                title: Some("Edit a.rs".into()),
                kind: Some(ToolKind::Edit),
                locations: Some(vec!["/work/a.rs".into()]),
                ..tool("t", ToolStatus::Pending)
            }),
            Update::AgentChunk(message("a", "Editing")),
            Update::Tool(ToolUpdate {
                content: Some(vec![diff.clone()]),
                ..tool("t", ToolStatus::Running)
            }),
            Update::Tool(tool("t", ToolStatus::Done)),
        ]);
        assert_eq!(chat.entries().len(), 3);
        assert_eq!(
            chat.entries()[1],
            Entry::Tool(ToolCall {
                id: "t".into(),
                title: "Edit a.rs".into(),
                kind: ToolKind::Edit,
                status: ToolStatus::Done,
                content: vec![diff],
                output: None,
                locations: vec!["/work/a.rs".into()],
                subagent: None,
                parent: None,
            })
        );
    }

    #[test]
    fn a_plan_is_replaced_within_its_turn() {
        let plan = |status| {
            vec![PlanStep {
                text: "Build".into(),
                status,
            }]
        };
        let chat = chat([
            Update::PromptSent("one".into()),
            Update::Plan(plan(PlanStatus::Pending)),
            Update::AgentChunk(message("a", "ok")),
            Update::Plan(plan(PlanStatus::Done)),
            Update::TurnEnded(TurnEnd::Done),
            Update::PromptSent("two".into()),
            Update::Plan(plan(PlanStatus::Running)),
        ]);
        let plans: Vec<_> = chat
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Plan(steps) => Some(steps[0].status),
                _ => None,
            })
            .collect();
        assert_eq!(plans, [PlanStatus::Done, PlanStatus::Running]);
    }

    #[test]
    fn answering_every_permission_resumes_the_turn() {
        let mut chat = chat([
            Update::PromptSent("test".into()),
            request("p1", "t1"),
            request("p2", "t2"),
        ]);
        assert_eq!(chat.state(), SessionState::NeedsYou);
        assert_eq!(chat.tool("t1").unwrap().title, "cargo test");

        let answer = |id: &str| Update::PermissionAnswered {
            id: id.into(),
            option: "allow".into(),
        };
        chat.apply(answer("p1"));
        assert_eq!(chat.state(), SessionState::NeedsYou);
        chat.apply(answer("p2"));
        assert_eq!(chat.state(), SessionState::Working);
        let Entry::Permission(permission) = &chat.entries()[2] else {
            panic!("{:?}", chat.entries());
        };
        assert_eq!(permission.answer, Answer::Chosen("allow".into()));
    }

    #[test]
    fn cancelling_closes_what_was_open() {
        let mut chat = chat([
            Update::PromptSent("test".into()),
            Update::Tool(tool("finished", ToolStatus::Done)),
            request("p", "open"),
            Update::TurnEnded(TurnEnd::Cancelled),
        ]);
        assert_eq!(chat.state(), SessionState::Idle);
        assert_eq!(chat.entries().last(), Some(&Entry::Cancelled));
        assert_eq!(chat.tool("finished").unwrap().status, ToolStatus::Done);
        assert_eq!(chat.tool("open").unwrap().status, ToolStatus::Cancelled);

        // A late answer does not revive the turn.
        chat.apply(Update::PermissionAnswered {
            id: "p".into(),
            option: "allow".into(),
        });
        assert_eq!(chat.state(), SessionState::Idle);
        let Entry::Permission(permission) = &chat.entries()[3] else {
            panic!("{:?}", chat.entries());
        };
        assert_eq!(permission.answer, Answer::Cancelled);
    }

    #[test]
    fn a_failed_turn_shows_its_reason_until_the_next_prompt() {
        let mut chat = chat([
            Update::PromptSent("hi".into()),
            Update::TurnEnded(TurnEnd::Failed("limit reached".into())),
        ]);
        assert_eq!(chat.state(), SessionState::Failed);
        assert_eq!(
            chat.entries().last(),
            Some(&Entry::Error("limit reached".into()))
        );

        chat.apply(Update::PromptSent("again".into()));
        assert_eq!(chat.state(), SessionState::Working);
    }

    #[test]
    fn a_queued_message_joins_the_chat_when_accepted() {
        let mut chat = Chat::default();
        let user = |text: &str| {
            Entry::User(Message {
                id: None,
                text: text.into(),
                ..Message::default()
            })
        };
        chat.apply(Update::PromptSent("one".into()));
        for id in ["a", "b"] {
            chat.apply(Update::Queued {
                id: id.into(),
                message: id.into(),
            });
        }
        assert_eq!((chat.entries().len(), chat.queued().len()), (1, 2));

        assert_eq!(chat.apply(Update::QueuedAccepted { id: "b".into() }), 1..2);
        assert_eq!(chat.entries(), [user("one"), user("b")]);

        // The turn ended first, so the message starts another one.
        chat.apply(Update::TurnEnded(TurnEnd::Done));
        chat.apply(Update::QueuedAccepted { id: "a".into() });
        assert_eq!(chat.state(), SessionState::Working);

        chat.apply(Update::Queued {
            id: "c".into(),
            message: "c".into(),
        });
        chat.apply(Update::QueuedRefused {
            id: "c".into(),
            reason: "no".into(),
        });
        // A refused message stays readable.
        assert_eq!(chat.entries()[3], user("c"));
        assert!(matches!(&chat.entries()[4], Entry::Error(reason) if reason.ends_with("no")));
        assert!(chat.queued().is_empty());
    }

    #[test]
    fn a_form_waits_until_it_is_answered() {
        let form = |id: &str| {
            Update::FormRequested(Form {
                id: id.into(),
                message: "Which?".into(),
                fields: Vec::new(),
                answer: FormAnswer::Waiting,
            })
        };
        let answered = |id: &str, answer| Update::FormAnswered {
            id: id.into(),
            answer,
        };
        let mut chat = chat([Update::PromptSent("go".into()), form("1"), form("2")]);
        chat.apply(request("p", "t"));
        assert_eq!(chat.apply(answered("1", FormAnswer::Skipped)), 1..5);
        assert_eq!(chat.state(), SessionState::NeedsYou);
        chat.apply(Update::PermissionAnswered {
            id: "p".into(),
            option: "allow".into(),
        });
        assert_eq!(chat.state(), SessionState::NeedsYou);
        chat.apply(answered("2", FormAnswer::Sent(Default::default())));
        assert_eq!(chat.state(), SessionState::Working);

        chat.apply(form("3"));
        chat.apply(Update::TurnEnded(TurnEnd::Cancelled));
        let Entry::Form(last) = &chat.entries()[5] else {
            panic!("{chat:?}")
        };
        assert_eq!(last.answer, FormAnswer::Cancelled);
        assert_eq!(chat.state(), SessionState::Idle);
    }

    #[test]
    fn a_compaction_changes_in_place() {
        let compaction = |id: &str, status, error: Option<&str>| Update::Compaction {
            id: id.into(),
            status,
            summary: None,
            error: error.map(Into::into),
        };
        let shown = |chat: &Chat, index: usize| match &chat.entries()[index] {
            Entry::Compaction(it) => (it.status, it.summary.clone(), it.error.clone()),
            other => panic!("{other:?}"),
        };
        let mut chat = chat([
            Update::PromptSent("go".into()),
            compaction("a", CompactionStatus::Running, None),
            Update::AgentChunk("hi".into()),
            compaction("a", CompactionStatus::Done, None),
        ]);
        for text in ["kept ", "this"] {
            chat.apply(Update::CompactionSummary {
                id: "a".into(),
                text: text.into(),
            });
        }
        assert_eq!(
            shown(&chat, 1),
            (CompactionStatus::Done, "kept this".into(), None)
        );
        chat.apply(compaction("b", CompactionStatus::Failed, Some("no room")));
        assert_eq!(shown(&chat, 3).2.as_deref(), Some("no room"));
        chat.apply(compaction("c", CompactionStatus::Running, None));
        chat.apply(Update::TurnEnded(TurnEnd::Cancelled));
        assert_eq!(shown(&chat, 4).0, CompactionStatus::Cancelled);
    }

    #[test]
    fn a_command_collects_its_output_and_a_message_its_images() {
        let output = |text: &str, exit_code| {
            Update::Tool(ToolUpdate {
                output: Some(OutputUpdate::Append(text.into())),
                exit_code,
                ..tool("t", ToolStatus::Running)
            })
        };
        let image = Image::new(b"GIF89a".to_vec()).unwrap();
        let picture = Message {
            images: vec![image.clone()],
            ..Message::default()
        };
        let chat = chat([
            Update::UserChunk("look".into()),
            Update::UserChunk(picture),
            output("one\n", None),
            output("two", Some(2)),
            Update::Tool(tool("t", ToolStatus::Failed)),
        ]);
        let [Entry::User(message), Entry::Tool(call)] = chat.entries() else {
            panic!("{chat:?}")
        };
        assert_eq!(
            (&*message.text, &message.images[..]),
            ("look", &[image][..])
        );
        let output = call.output.as_ref().unwrap();
        assert_eq!((output.text(), output.exit_code), ("one\ntwo", Some(2)));

        let mut chat = chat;
        chat.apply(Update::Tool(ToolUpdate {
            output: Some(OutputUpdate::Replace("all".into())),
            ..tool("t", ToolStatus::Done)
        }));
        assert_eq!(
            chat.tool("t").unwrap().output.as_ref().unwrap().text(),
            "all"
        );
    }
}
