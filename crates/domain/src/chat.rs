//! A session's chat: its entries and state, built by [`Chat::apply`] from updates.

use std::{ops::Range, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionState {
    #[default]
    Idle,
    Working,
    /// A permission request waits for the user.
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
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    User(Message),
    Agent(Message),
    Thought(Message),
    Tool(ToolCall),
    Plan(Vec<PlanStep>),
    Permission(Permission),
    /// The user stopped the turn.
    Cancelled,
    Error(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub id: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub title: String,
    pub kind: ToolKind,
    pub status: ToolStatus,
    pub content: Vec<ToolContent>,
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

/// New values for a tool call. `None` keeps the current value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolUpdate {
    pub id: String,
    pub title: Option<String>,
    pub kind: Option<ToolKind>,
    pub status: Option<ToolStatus>,
    pub content: Option<Vec<ToolContent>>,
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
    PromptSent(String),
    /// The user sent a message during a turn.
    Queued {
        id: String,
        text: String,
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
            Update::TurnEnded(_) => Some(0),
            Update::UserChunk(_) | Update::AgentChunk(_) | Update::ThoughtChunk(_) => {
                self.entries.len().checked_sub(1)
            }
            Update::PromptSent(_)
            | Update::Queued { .. }
            | Update::QueuedAccepted { .. }
            | Update::QueuedRefused { .. } => None,
        };
        let first = first.unwrap_or(self.entries.len());
        match update {
            Update::PromptSent(text) => {
                self.entries.push(Entry::User(Message { id: None, text }));
                self.state = SessionState::Working;
            }
            Update::Queued { id, text } => self.queued.push(Queued { id, text }),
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
            Update::TurnEnded(end) => self.end_turn(end),
        }
        first..self.entries.len()
    }

    /// Moves a queued message to the entries.
    fn unqueue(&mut self, id: &str) {
        if let Some(index) = self.queued.iter().position(|queued| queued.id == id) {
            let text = self.queued.remove(index).text;
            self.entries.push(Entry::User(Message { id: None, text }));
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
        let mut still_waiting = false;
        for permission in self.waiting_permissions() {
            if permission.id == id {
                permission.answer = Answer::Chosen(option.clone());
            } else {
                still_waiting = true;
            }
        }
        if self.state == SessionState::NeedsYou && !still_waiting {
            self.state = SessionState::Working;
        }
    }

    fn end_turn(&mut self, end: TurnEnd) {
        // Nothing can answer these any more.
        for permission in self.waiting_permissions() {
            permission.answer = Answer::Cancelled;
        }
        if end != TurnEnd::Done {
            for entry in &mut self.entries {
                if let Entry::Tool(tool) = entry
                    && !tool.status.is_finished()
                {
                    tool.status = ToolStatus::Cancelled;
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
            locations,
            subagent,
            parent,
        } = update;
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
                    text: "say hi".into()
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
            })
        };
        chat.apply(Update::PromptSent("one".into()));
        for id in ["a", "b"] {
            chat.apply(Update::Queued {
                id: id.into(),
                text: id.into(),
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
            text: "c".into(),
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
}
