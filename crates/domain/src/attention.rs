//! Decides when a session asks for the user's attention.

use crate::{chat::SessionState, state::Settings};

/// What happened in a session that the user may want to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Happening {
    NeedsYou,
    Done,
    Failed,
}

impl Happening {
    pub fn of(state: SessionState) -> Option<Self> {
        match state {
            SessionState::NeedsYou => Some(Self::NeedsYou),
            SessionState::Done => Some(Self::Done),
            SessionState::Failed => Some(Self::Failed),
            SessionState::Idle | SessionState::Working => None,
        }
    }

    /// Whether to raise a desktop notification. `watched` means that the chat is
    /// focused in the foreground window.
    pub fn notifies(self, settings: &Settings, muted: bool, watched: bool) -> bool {
        let wanted = match self {
            Self::NeedsYou => settings.notify_needs_you,
            Self::Done => settings.notify_done,
            Self::Failed => settings.notify_failed,
        };
        wanted && !muted && !watched
    }
}

/// The mark on a session that the user has not seen since something happened.
/// Muting does not affect it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unseen(Option<Happening>);

impl Unseen {
    pub fn get(self) -> Option<Happening> {
        self.0
    }

    pub fn state_changed(&mut self, state: SessionState, watched: bool) {
        self.0 = Happening::of(state).filter(|_| !watched);
    }

    pub fn opened(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Happening; 3] = [Happening::NeedsYou, Happening::Done, Happening::Failed];

    #[test]
    fn each_rule_silences_on_its_own() {
        let settings = Settings::default();
        for happening in ALL {
            assert!(happening.notifies(&settings, false, false));
            assert!(!happening.notifies(&settings, true, false), "muted");
            assert!(!happening.notifies(&settings, false, true), "watched");
        }
        let notified = |settings: &Settings| ALL.map(|it| it.notifies(settings, false, false));
        let off = Settings {
            notify_needs_you: false,
            ..Settings::default()
        };
        assert_eq!(notified(&off), [false, true, true]);
        let off = Settings {
            notify_done: false,
            ..Settings::default()
        };
        assert_eq!(notified(&off), [true, false, true]);
        let off = Settings {
            notify_failed: false,
            ..Settings::default()
        };
        assert_eq!(notified(&off), [true, true, false]);
    }

    #[test]
    fn marks_what_was_not_seen_until_opened() {
        let mut unseen = Unseen::default();
        unseen.state_changed(SessionState::Done, true);
        assert_eq!(unseen.get(), None);
        unseen.state_changed(SessionState::NeedsYou, false);
        assert_eq!(unseen.get(), Some(Happening::NeedsYou));
        // Answering resumes the turn.
        unseen.state_changed(SessionState::Working, false);
        assert_eq!(unseen.get(), None);
        unseen.state_changed(SessionState::Failed, false);
        unseen.opened();
        assert_eq!(unseen.get(), None);
    }
}
