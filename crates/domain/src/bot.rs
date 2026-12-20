//! Bots: named agents with their own folder, role and main chat.
//!
//! Saving one checks that its folder exists, which is this module's only I/O.

use std::path::PathBuf;

use crate::state::{AppState, Bot, Owner, Tab};

/// What the user fills in to create or edit a bot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BotDraft {
    pub name: String,
    pub folder: PathBuf,
    pub role_prompt: String,
    pub model: Option<String>,
    pub avatar: Option<String>,
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum BotError {
    #[error("Give the bot a name")]
    NoName,
    #[error("The folder {} does not exist", .0.display())]
    MissingFolder(PathBuf),
}

impl BotDraft {
    fn checked(self) -> Result<Self, BotError> {
        let some = |text: Option<String>| {
            text.map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty())
        };
        let name = self.name.trim().to_owned();
        if name.is_empty() {
            return Err(BotError::NoName);
        }
        if !self.folder.is_dir() {
            return Err(BotError::MissingFolder(self.folder));
        }
        Ok(Self {
            name,
            model: some(self.model),
            avatar: some(self.avatar),
            ..self
        })
    }
}

impl Bot {
    /// The first line of the role, for lists.
    pub fn role_excerpt(&self) -> &str {
        self.role_prompt.trim().lines().next().unwrap_or_default()
    }

    /// Makes `session` the chat that the bot opens from now on.
    pub fn set_primary_session(&mut self, session: String) {
        self.older_sessions.retain(|older| *older != session);
        if let Some(previous) = self.primary_session.replace(session)
            && Some(&previous) != self.primary_session.as_ref()
        {
            self.older_sessions.insert(0, previous);
        }
    }

    /// Removes a session that does not exist any more.
    pub fn forget_session(&mut self, session: &str) {
        self.older_sessions.retain(|older| older != session);
        if self.primary_session.as_deref() == Some(session) {
            self.primary_session = None;
        }
    }
}

impl AppState {
    pub fn bot(&self, id: &str) -> Option<&Bot> {
        self.bots.iter().find(|bot| bot.id == id)
    }

    pub fn bot_mut(&mut self, id: &str) -> Option<&mut Bot> {
        self.bots.iter_mut().find(|bot| bot.id == id)
    }

    /// Creates a bot, or edits the one with `id`. Returns its id.
    pub fn save_bot(&mut self, id: Option<&str>, draft: BotDraft) -> Result<String, BotError> {
        let BotDraft {
            name,
            folder,
            role_prompt,
            model,
            avatar,
        } = draft.checked()?;
        if let Some(bot) = id.and_then(|id| self.bot_mut(id)) {
            *bot = Bot {
                name,
                folder,
                role_prompt,
                model,
                avatar,
                ..bot.clone()
            };
            return Ok(bot.id.clone());
        }
        let id = next_id("bot", self.bots.iter().map(|bot| bot.id.as_str()));
        self.bots.push(Bot {
            id: id.clone(),
            name,
            folder,
            role_prompt,
            model,
            avatar,
            muted: false,
            primary_session: None,
            older_sessions: Vec::new(),
        });
        Ok(id)
    }

    /// Also closes the bot's tabs and unlinks its reminders.
    pub fn remove_bot(&mut self, id: &str) {
        self.bots.retain(|bot| bot.id != id);
        let owner = Owner::Bot(id.to_owned());
        self.layout
            .retain_all_tabs(|tab| !matches!(tab, Tab::Chat { owner: of, .. } if *of == owner));
        self.unlink_reminders(&owner);
    }
}

/// An id that none of `used` has, such as `bot-3`.
pub(crate) fn next_id<'a>(kind: &str, used: impl Iterator<Item = &'a str>) -> String {
    let highest = used
        .filter_map(|id| {
            id.strip_prefix(kind)?
                .strip_prefix('-')?
                .parse::<u64>()
                .ok()
        })
        .max()
        .unwrap_or(0);
    format!("{kind}-{}", highest + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(name: &str, folder: PathBuf) -> BotDraft {
        BotDraft {
            name: name.into(),
            folder,
            role_prompt: "\nWrite.\nMore".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_bot_needs_a_name_and_an_existing_folder() {
        let folder = tempfile::tempdir().unwrap();
        let mut state = AppState::default();
        assert_eq!(
            state.save_bot(None, draft("  ", folder.path().into())),
            Err(BotError::NoName)
        );
        let missing = folder.path().join("gone");
        let error = state
            .save_bot(None, draft("A", missing.clone()))
            .unwrap_err();
        assert!(error.to_string().contains(missing.to_str().unwrap()));
        assert!(state.bots.is_empty());
    }

    #[test]
    fn creates_edits_and_removes_bots() {
        let folder = tempfile::tempdir().unwrap();
        let mut state = AppState::default();
        let first = state
            .save_bot(None, draft(" One ", folder.path().into()))
            .unwrap();
        let second = state
            .save_bot(None, draft("Two", folder.path().into()))
            .unwrap();
        assert_ne!(first, second);
        assert_eq!(
            (&*state.bots[0].name, state.bots[0].role_excerpt()),
            ("One", "Write.")
        );

        state
            .bot_mut(&first)
            .unwrap()
            .set_primary_session("s1".into());
        let model = BotDraft {
            model: Some(" opus ".into()),
            ..draft("New", folder.path().into())
        };
        assert_eq!(state.save_bot(Some(&first), model).unwrap(), first);
        let bot = state.bot(&first).unwrap();
        assert_eq!((&*bot.name, bot.model.as_deref()), ("New", Some("opus")));
        // Editing keeps the chat.
        assert_eq!(bot.primary_session.as_deref(), Some("s1"));

        let tab = Tab::Chat {
            owner: Owner::Bot(first.clone()),
            session_id: "s1".into(),
        };
        state.layout.open_tab(tab);
        state.remove_bot(&first);
        assert!(state.bot(&first).is_none() && state.layout.tabs.is_empty());
        // Ids of existing bots are never given again.
        let third = state
            .save_bot(None, draft("Three", folder.path().into()))
            .unwrap();
        assert_ne!(third, second);
    }

    #[test]
    fn a_new_chat_keeps_the_older_ones() {
        let folder = tempfile::tempdir().unwrap();
        let mut state = AppState::default();
        let id = state
            .save_bot(None, draft("A", folder.path().into()))
            .unwrap();
        let bot = state.bot_mut(&id).unwrap();
        for session in ["s1", "s2", "s2", "s3", "s1"] {
            bot.set_primary_session(session.into());
        }
        assert_eq!(bot.primary_session.as_deref(), Some("s1"));
        assert_eq!(bot.older_sessions, ["s3", "s2"]);
        bot.forget_session("s3");
        bot.forget_session("s1");
        assert_eq!(
            (&bot.primary_session, &bot.older_sessions[..]),
            (&None, &["s2".into()][..])
        );
    }
}
