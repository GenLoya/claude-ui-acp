//! The persisted app state: one versioned JSON file.
//!
//! This module does file I/O, in [`AppState::load`] and [`AppState::save`] only.

use std::{
    fs::{self, File},
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use chrono::{DateTime, NaiveDateTime, NaiveTime, Utc, Weekday};
use serde::{Deserialize, Serialize};

/// The schema version this build reads and writes.
pub const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppState {
    version: u32,
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub bots: Vec<Bot>,
    #[serde(default)]
    pub reminders: Vec<Reminder>,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub layout: Layout,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            version: VERSION,
            projects: Vec::new(),
            bots: Vec::new(),
            reminders: Vec::new(),
            settings: Settings::default(),
            layout: Layout::default(),
        }
    }
}

/// A registered folder, identified by its path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub path: PathBuf,
    #[serde(default)]
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bot {
    pub id: String,
    pub name: String,
    pub folder: PathBuf,
    pub role_prompt: String,
    #[serde(default)]
    pub model: Option<String>,
    /// A color or an emoji.
    #[serde(default)]
    pub avatar: Option<String>,
    #[serde(default)]
    pub muted: bool,
    /// The session that opening the bot resumes.
    #[serde(default)]
    pub primary_session: Option<String>,
    /// Sessions that "New chat" replaced.
    #[serde(default)]
    pub older_sessions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reminder {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub link: Option<Owner>,
    pub schedule: Schedule,
    pub enabled: bool,
    /// The armed fire time. In the past at launch means it was missed.
    /// `None` when disabled, or when a one-off reminder has completed.
    #[serde(default)]
    pub next_fire: Option<DateTime<Utc>>,
}

/// When a reminder fires, in local time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    Once { at: NaiveDateTime },
    Daily { time: NaiveTime },
    Weekly { days: Vec<Weekday>, time: NaiveTime },
}

/// What a chat or a reminder belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    /// A project, by folder.
    Project(PathBuf),
    /// A bot, by id.
    Bot(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Overrides the discovery of the ACP adapter.
    pub adapter_path: Option<PathBuf>,
    pub notify_needs_you: bool,
    pub notify_done: bool,
    pub notify_failed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            adapter_path: None,
            notify_needs_you: true,
            notify_done: true,
            notify_failed: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub left_visible: bool,
    pub right_visible: bool,
    /// Panel widths in logical pixels.
    pub left_width: f32,
    pub right_width: f32,
    pub left_tab: LeftTab,
    pub settings_page: SettingsPage,
    pub right_tab: RightTab,
    /// Whose tabs are in `tabs`. Each section has its own.
    pub section: Section,
    pub tabs: Vec<Tab>,
    /// Index into `tabs`.
    pub active_tab: Option<usize>,
    /// The tabs of the other section, and its active one.
    pub hidden_tabs: Vec<Tab>,
    pub hidden_active_tab: Option<usize>,
}

/// What the center shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Bots,
    Projects,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            left_visible: true,
            right_visible: true,
            left_width: 300.0,
            right_width: 380.0,
            left_tab: LeftTab::Projects,
            settings_page: SettingsPage::Notifications,
            right_tab: RightTab::Git,
            section: Section::Projects,
            tabs: Vec::new(),
            active_tab: None,
            hidden_tabs: Vec::new(),
            hidden_active_tab: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftTab {
    Bots,
    Projects,
    Reminders,
    /// Takes the place of the tabs in the center.
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsPage {
    Notifications,
    ClaudeCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RightTab {
    Git,
    Files,
    Agents,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Tab {
    /// Until the first message, `session_id` is one from [`Layout::unstarted_id`].
    Chat {
        owner: Owner,
        session_id: String,
    },
    File {
        project: PathBuf,
        path: PathBuf,
    },
    /// The changes of one file in the working tree, or the staged ones.
    Diff {
        project: PathBuf,
        path: PathBuf,
        staged: bool,
    },
}

/// Claude Code's own ids are UUIDs.
const UNSTARTED: &str = "new-";

impl Tab {
    /// The section that a chat belongs to. Files and diffs go with any.
    pub fn section(&self) -> Option<Section> {
        match self {
            Self::Chat {
                owner: Owner::Bot(_),
                ..
            } => Some(Section::Bots),
            Self::Chat {
                owner: Owner::Project(_),
                ..
            } => Some(Section::Projects),
            Self::File { .. } | Self::Diff { .. } => None,
        }
    }
}

impl Layout {
    /// Brings back the tabs of `section`, as they were.
    pub fn show(&mut self, section: Section) {
        if self.section != section {
            self.swap();
        }
    }

    fn swap(&mut self) {
        self.section = match self.section {
            Section::Bots => Section::Projects,
            Section::Projects => Section::Bots,
        };
        std::mem::swap(&mut self.tabs, &mut self.hidden_tabs);
        std::mem::swap(&mut self.active_tab, &mut self.hidden_active_tab);
    }

    /// The tabs of both sections.
    pub fn all_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().chain(&self.hidden_tabs)
    }

    /// Puts each chat in its own section. Older versions kept all of them together.
    pub fn sort_tabs(&mut self) {
        for _ in 0..2 {
            let section = self.section;
            let strays = |tab: &Tab| tab.section().is_some_and(|of| of != section);
            let moved: Vec<_> = self
                .tabs
                .iter()
                .filter(|tab| strays(tab))
                .cloned()
                .collect();
            let active = self.active_tab.and_then(|index| self.tabs.get(index));
            let active = active.filter(|tab| strays(tab)).cloned();
            self.retain_tabs(|tab| !strays(tab));
            self.swap();
            for tab in moved {
                if !self.tabs.contains(&tab) {
                    self.tabs.push(tab);
                }
            }
            if let Some(index) = self
                .tabs
                .iter()
                .position(|tab| Some(tab) == active.as_ref())
            {
                self.active_tab = Some(index);
            } else if self.active_tab.is_none() && !self.tabs.is_empty() {
                self.active_tab = Some(0);
            }
        }
    }

    /// Activates `tab`, adding it at the end unless it is already open.
    pub fn open_tab(&mut self, tab: Tab) {
        let index = self
            .tabs
            .iter()
            .position(|open| *open == tab)
            .unwrap_or_else(|| {
                self.tabs.push(tab);
                self.tabs.len() - 1
            });
        self.active_tab = Some(index);
    }

    pub fn activate_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active_tab = Some(index);
        }
    }

    /// Closes a tab. Closing the active one activates the tab that takes its
    /// place, or the new last tab.
    pub fn close_tab(&mut self, index: usize) {
        let mut position = 0..;
        self.retain_tabs(|_| position.next() != Some(index));
    }

    /// Moves a tab to position `to`. The active tab stays active.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active_tab = self.active_tab.map(|active| {
            if active == from {
                to
            } else if from < active && active <= to {
                active - 1
            } else if to <= active && active < from {
                active + 1
            } else {
                active
            }
        });
    }

    /// Drops the tabs that a restart cannot bring back: files that `exists`
    /// rejects, and chats without a message, which Claude Code does not keep.
    pub fn drop_lost_tabs(&mut self, exists: impl Fn(&Path) -> bool) {
        self.retain_all_tabs(|tab| match tab {
            Tab::File { path, .. } => exists(path),
            Tab::Chat { session_id, .. } => !Self::is_unstarted(session_id),
            Tab::Diff { .. } => true,
        });
    }

    /// The id, in this run of the app, of a chat without a message.
    pub fn unstarted_id(number: usize) -> String {
        format!("{UNSTARTED}{number}")
    }

    pub fn is_unstarted(session_id: &str) -> bool {
        session_id.starts_with(UNSTARTED)
    }

    /// Gives the tab of an unstarted chat its real session id.
    pub fn chat_started(&mut self, unstarted: &str, id: &str) {
        for tab in self.tabs.iter_mut().chain(&mut self.hidden_tabs) {
            if let Tab::Chat { session_id, .. } = tab
                && session_id == unstarted
            {
                *session_id = id.to_owned();
            }
        }
    }

    /// Closes the tabs of both sections that `keep` rejects.
    pub fn retain_all_tabs(&mut self, mut keep: impl FnMut(&Tab) -> bool) {
        for _ in 0..2 {
            self.retain_tabs(&mut keep);
            self.swap();
        }
    }

    /// Keeps the active tab active, or else activates the one that takes its place.
    fn retain_tabs(&mut self, mut keep: impl FnMut(&Tab) -> bool) {
        let active = self.active_tab;
        let mut kept_before_active = 0;
        let mut index = 0;
        self.tabs.retain(|tab| {
            let kept = keep(tab);
            if kept && active.is_some_and(|active| index < active) {
                kept_before_active += 1;
            }
            index += 1;
            kept
        });
        self.active_tab = match (active, self.tabs.len()) {
            (None, _) | (_, 0) => None,
            (Some(_), len) => Some(kept_before_active.min(len - 1)),
        };
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("cannot access {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{} is not a valid state file: {reason}", path.display())]
    Corrupt { path: PathBuf, reason: String },
    #[error(
        "{} has version {found}, but this app only knows up to version {VERSION}; it was left unchanged",
        path.display()
    )]
    FutureVersion { path: PathBuf, found: u32 },
}

impl AppState {
    /// Reads the state file. A missing file is the default state.
    pub fn load(path: &Path) -> Result<Self, StateError> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(io_error(path, error)),
        };
        check_version(path, &bytes)?;
        serde_json::from_slice(&bytes).map_err(|error| corrupt(path, error))
    }

    /// Replaces the state file atomically, creating its folder if needed.
    ///
    /// Refuses to replace a file of a future version. A corrupt file is kept
    /// next to the new one, with the extension `corrupt`.
    pub fn save(&self, path: &Path) -> Result<(), StateError> {
        match Self::load(path) {
            Ok(_) => {}
            Err(StateError::Corrupt { .. }) => {
                fs::rename(path, path.with_extension("corrupt")).map_err(|e| io_error(path, e))?;
            }
            Err(error) => return Err(error),
        }
        self.write(path).map_err(|error| io_error(path, error))
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let temp = path.with_extension("tmp");
        let mut file = File::create(&temp)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        // The data must be on disk before the rename makes it the state file.
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    }
}

/// Reads the version on its own, because a future schema may not parse as ours.
fn check_version(path: &Path, bytes: &[u8]) -> Result<(), StateError> {
    #[derive(Deserialize)]
    struct Header {
        version: u32,
    }
    let Header { version } = serde_json::from_slice(bytes).map_err(|error| corrupt(path, error))?;
    match version {
        VERSION => Ok(()),
        0 => Err(corrupt(path, "version 0 does not exist")),
        found => Err(StateError::FutureVersion {
            path: path.into(),
            found,
        }),
    }
}

fn io_error(path: &Path, source: io::Error) -> StateError {
    StateError::Io {
        path: path.into(),
        source,
    }
}

fn corrupt(path: &Path, reason: impl ToString) -> StateError {
    StateError::Corrupt {
        path: path.into(),
        reason: reason.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    fn sample() -> AppState {
        let nine = NaiveTime::from_hms_opt(9, 0, 0).unwrap();
        let once = NaiveDate::from_ymd_opt(2027, 1, 2).unwrap().and_time(nine);
        let reminder = |id: &str, link, schedule| Reminder {
            id: id.into(),
            title: "Stand-up".into(),
            message: Some("Bring notes".into()),
            link,
            schedule,
            enabled: true,
            next_fire: Some(once.and_utc()),
        };
        AppState {
            projects: vec![Project {
                path: "/work/demo".into(),
                muted: true,
            }],
            bots: vec![Bot {
                id: "bot-1".into(),
                name: "Release notes".into(),
                folder: "/work/demo".into(),
                role_prompt: "Write release notes.\nBe brief.".into(),
                model: Some("opus".into()),
                avatar: Some("🦐".into()),
                muted: false,
                primary_session: Some("session-2".into()),
                older_sessions: vec!["session-1".into()],
            }],
            reminders: vec![
                reminder("r-1", None, Schedule::Once { at: once }),
                reminder(
                    "r-2",
                    Some(Owner::Bot("bot-1".into())),
                    Schedule::Daily { time: nine },
                ),
                reminder(
                    "r-3",
                    Some(Owner::Project("/work/demo".into())),
                    Schedule::Weekly {
                        days: vec![Weekday::Mon, Weekday::Fri],
                        time: nine,
                    },
                ),
            ],
            settings: Settings {
                adapter_path: Some("/opt/claude-agent-acp".into()),
                notify_done: false,
                ..Settings::default()
            },
            layout: Layout {
                left_visible: false,
                left_width: 280.5,
                right_tab: RightTab::Files,
                tabs: vec![
                    Tab::Chat {
                        owner: Owner::Bot("bot-1".into()),
                        session_id: "session-2".into(),
                    },
                    Tab::File {
                        project: "/work/demo".into(),
                        path: "/work/demo/src/main.rs".into(),
                    },
                ],
                active_tab: Some(1),
                ..Layout::default()
            },
            ..AppState::default()
        }
    }

    fn state_path(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("claude-ui").join("state.json")
    }

    /// Writes `content` as the state file and returns its path.
    fn existing(dir: &tempfile::TempDir, content: &str) -> PathBuf {
        let path = state_path(dir);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn missing_file_loads_the_default_state() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            AppState::load(&state_path(&dir)).unwrap(),
            AppState::default()
        );
    }

    #[test]
    fn round_trips_and_replaces_without_leaving_a_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = state_path(&dir);

        AppState::default().save(&path).unwrap();
        sample().save(&path).unwrap();

        assert_eq!(AppState::load(&path).unwrap(), sample());
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn omitted_fields_take_their_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = existing(&dir, r#"{"version":1,"layout":{"left_visible":false}}"#);

        let state = AppState::load(&path).unwrap();

        assert!(!state.layout.left_visible);
        assert!(state.layout.right_visible);
        assert!(state.settings.notify_done);
    }

    #[test]
    fn corrupt_file_is_reported_and_kept_aside_on_save() {
        for content in [
            "{\"version\":1,\"proj",
            "",
            "{}",
            r#"{"version":1,"projects":5}"#,
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = existing(&dir, content);

            assert!(
                matches!(AppState::load(&path), Err(StateError::Corrupt { .. })),
                "{content:?}"
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), content);

            sample().save(&path).unwrap();
            assert_eq!(AppState::load(&path).unwrap(), sample());
            assert_eq!(
                fs::read_to_string(path.with_extension("corrupt")).unwrap(),
                content
            );
        }
    }

    #[test]
    fn future_version_is_neither_loaded_nor_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        // `projects` has a shape this version cannot parse.
        let content = r#"{"version":2,"projects":{"by_id":{}}}"#;
        let path = existing(&dir, content);

        assert!(matches!(
            AppState::load(&path),
            Err(StateError::FutureVersion { found: 2, .. })
        ));
        assert!(matches!(
            sample().save(&path),
            Err(StateError::FutureVersion { found: 2, .. })
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), content);
    }

    fn file(name: &str) -> Tab {
        Tab::File {
            project: "/work".into(),
            path: Path::new("/work").join(name),
        }
    }

    fn chat(session: &str) -> Tab {
        Tab::Chat {
            owner: Owner::Project("/work".into()),
            session_id: session.into(),
        }
    }

    fn layout(tabs: impl Into<Vec<Tab>>, active: usize) -> Layout {
        Layout {
            tabs: tabs.into(),
            active_tab: Some(active),
            ..Layout::default()
        }
    }

    #[test]
    fn opening_a_tab_twice_focuses_the_first() {
        let mut layout = Layout::default();
        layout.open_tab(file("a"));
        layout.open_tab(chat("1"));
        layout.open_tab(file("a"));
        assert_eq!(
            (layout.tabs, layout.active_tab),
            (vec![file("a"), chat("1")], Some(0))
        );
    }

    #[test]
    fn closing_keeps_a_sensible_active_tab() {
        for (active, closed, expected) in [(2, 0, 1), (0, 2, 0), (1, 1, 1), (2, 2, 1)] {
            let mut layout = layout([file("a"), file("b"), file("c")], active);
            layout.close_tab(closed);
            assert_eq!(layout.tabs.len(), 2);
            assert_eq!(
                layout.active_tab,
                Some(expected),
                "closed {closed} with {active} active"
            );
        }
        let mut layout = layout([file("a")], 0);
        layout.close_tab(0);
        assert_eq!(layout.active_tab, None);
    }

    #[test]
    fn moving_a_tab_never_changes_which_tab_is_active() {
        let tabs = [file("a"), file("b"), file("c"), file("d")];
        for active in 0..4 {
            for from in 0..4 {
                for to in 0..4 {
                    let mut layout = layout(tabs.clone(), active);
                    layout.move_tab(from, to);
                    assert_eq!(layout.tabs[to], tabs[from]);
                    assert_eq!(layout.tabs[layout.active_tab.unwrap()], tabs[active]);
                }
            }
        }
    }

    #[test]
    fn restoring_drops_only_the_tabs_of_missing_files() {
        let tabs = [file("gone"), chat("1"), file("kept"), file("gone-too")];
        let exists = |path: &Path| path.ends_with("kept");

        let mut on_chat = layout(tabs.clone(), 1);
        on_chat.drop_lost_tabs(exists);
        assert_eq!(on_chat.tabs, [chat("1"), file("kept")]);
        assert_eq!(on_chat.active_tab, Some(0));

        let mut on_missing = layout(tabs, 3);
        on_missing.drop_lost_tabs(exists);
        assert_eq!(on_missing.active_tab, Some(1));
    }

    #[test]
    fn each_section_has_its_own_tabs() {
        let chat = |owner: &Owner, id: &str| Tab::Chat {
            owner: owner.clone(),
            session_id: id.into(),
        };
        let (bot, project) = (Owner::Bot("b".into()), Owner::Project("/p".into()));
        let file = Tab::File {
            project: "/p".into(),
            path: "/p/a".into(),
        };
        // An older version had them together.
        let mut layout = Layout {
            tabs: vec![chat(&project, "1"), chat(&bot, "2"), file.clone()],
            active_tab: Some(1),
            ..Layout::default()
        };
        layout.sort_tabs();
        assert_eq!(layout.tabs, [chat(&project, "1"), file]);
        assert_eq!(layout.active_tab, Some(1));
        let sorted = layout.clone();
        layout.sort_tabs();
        assert_eq!(layout, sorted);

        layout.show(Section::Bots);
        assert_eq!(layout.tabs, [chat(&bot, "2")]);
        layout.close_tab(0);
        layout.show(Section::Projects);
        assert_eq!((layout.tabs.len(), layout.active_tab), (2, Some(1)));
        layout.show(Section::Bots);
        assert_eq!((layout.tabs.len(), layout.active_tab), (0, None));

        layout.chat_started("1", "real");
        assert!(layout.all_tabs().any(|tab| *tab == chat(&project, "real")));
        layout.retain_all_tabs(|tab| tab.section().is_none());
        assert_eq!(
            (layout.section, layout.hidden_tabs.len()),
            (Section::Bots, 1)
        );
    }
}
