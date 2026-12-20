//! The main window: left sidebar, center tabs, right panel and status bar.

mod attention;
mod dialogs;
mod panels;
mod rails;
mod sessions;
mod sidebar;
mod status_bar;
mod tabs;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

use domain::{
    attention::Unseen,
    options::SessionOption,
    state::{self, AppState, LeftTab, Owner, Section},
    usage::UsageWindow,
};
use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyBinding, ParentElement as _, Pixels, Render, SharedString, Styled as _, Subscription, Task,
    Window, actions, deferred, div, px,
};
use gpui_component::{
    ActiveTheme as _, h_flex,
    resizable::{ResizableState, h_resizable, resizable_panel},
    v_flex,
};

use super::{
    agents_panel::AgentsPanel,
    chat::ChatView,
    diff_tab::DiffTab,
    file_tab::FileTab,
    quick_open::QuickOpen,
    settings_view::{SettingsChanged, SettingsView},
};
use crate::{
    adapters::{
        acp::{Features, PastSession},
        notifier::Notifier,
    },
    claude::Claude,
    session::Session,
};
use panels::{ProjectPanels, ProjectWatch};

actions!(
    workspace,
    [
        ToggleLeftPanel,
        ToggleRightPanel,
        CloseTab,
        Save,
        OpenQuickly,
        RevealInTree
    ]
);

/// A keystroke with the platform's main modifier: Cmd on macOS, else Ctrl.
macro_rules! secondary {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

#[cfg(test)]
mod tests;

const KEY_CONTEXT: &str = "Workspace";

/// Positions of the side panels in the resizable group.
const LEFT: usize = 0;
const RIGHT: usize = 2;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(secondary!("b"), ToggleLeftPanel, Some(KEY_CONTEXT)),
        KeyBinding::new(secondary!("alt-b"), ToggleRightPanel, Some(KEY_CONTEXT)),
        KeyBinding::new(secondary!("w"), CloseTab, Some(KEY_CONTEXT)),
        KeyBinding::new(secondary!("s"), Save, Some(KEY_CONTEXT)),
        KeyBinding::new(secondary!("p"), OpenQuickly, Some(KEY_CONTEXT)),
        KeyBinding::new(secondary!("shift-e"), RevealInTree, Some(KEY_CONTEXT)),
    ]);
}

/// The tabs that go with a sidebar. Reminders open nothing, so they leave the
/// center as it is.
fn section(tab: LeftTab) -> Option<Section> {
    match tab {
        LeftTab::Bots => Some(Section::Bots),
        LeftTab::Projects => Some(Section::Projects),
        LeftTab::Reminders | LeftTab::Settings => None,
    }
}

/// What the window needs from outside.
pub struct Services {
    pub claude: Rc<dyn Claude>,
    pub notifier: Rc<dyn Notifier>,
    /// Where the state is saved. `None` keeps it in memory only.
    pub state_path: Option<PathBuf>,
    /// Holds the user's own `.claude` folder.
    pub home: Option<PathBuf>,
}

/// A session that runs in this window, with or without a tab.
struct OpenChat {
    /// The `session_id` of its tab.
    id: String,
    owner: Owner,
    session: Entity<Session>,
    view: Entity<ChatView>,
    unseen: Unseen,
    /// A copy of another session, which is stored from the start.
    forked: bool,
    _subscriptions: [Subscription; 2],
}

struct OpenFile {
    view: Entity<FileTab>,
    _subscription: Subscription,
}

pub struct Workspace {
    state: AppState,
    services: Services,
    chats: Vec<OpenChat>,
    /// How many chats were started in this run.
    started: usize,
    files: HashMap<PathBuf, OpenFile>,
    /// By project, path and whether it shows the staged changes.
    diffs: HashMap<(PathBuf, PathBuf, bool), Entity<DiffTab>>,
    /// Claude Code's own history of each project and bot folder.
    past: HashMap<PathBuf, Vec<PastSession>>,
    /// What the agent supports, as far as it has told.
    features: Features,
    /// The sessions that are being renamed or deleted.
    busy: HashSet<String>,
    usage: Vec<UsageWindow>,
    /// The models that the last opened session offers.
    models: Option<SessionOption>,
    /// The project whose panels show while no tab is open.
    selected: Option<PathBuf>,
    /// The bot that is open in the Bots section, also without a tab.
    selected_bot: Option<String>,
    settings: Entity<SettingsView>,
    /// The projects whose sessions are hidden.
    collapsed: HashSet<Owner>,
    /// The projects and bots that show every session.
    unfolded: HashSet<Owner>,
    missing_folders: HashSet<PathBuf>,
    project_panels: HashMap<PathBuf, ProjectPanels>,
    agents: Entity<AgentsPanel>,
    watch: Option<ProjectWatch>,
    quick_open: Option<(Entity<QuickOpen>, Subscription)>,
    /// Sleeps until the next reminder or minute.
    clock: Task<()>,
    /// The last problem, shown in the status bar.
    notice: Option<SharedString>,
    panels: Entity<ResizableState>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

impl Workspace {
    pub fn new(
        mut state: AppState,
        services: Services,
        notice: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        state.layout.sort_tabs();
        state.layout.drop_lost_tabs(|path| path.is_file());
        if let Some(section) = section(state.layout.left_tab) {
            state.layout.show(section);
        }
        let focus = cx.focus_handle();
        // Key bindings only reach the workspace while focus is inside it.
        window.focus(&focus, cx);
        let agents = cx.new(|cx| AgentsPanel::new(services.home.as_deref(), cx));
        let (settings, page) = (state.settings.clone(), state.layout.settings_page);
        let settings = cx.new(|cx| SettingsView::new(settings, page, window, cx));
        let subscriptions = [
            cx.subscribe(&settings, |this, _, SettingsChanged(settings), cx| {
                this.state.settings = settings.clone();
                this.save(cx);
            }),
            Self::follow_agents(&agents, window, cx),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.window_activated(cx);
                }
            }),
        ];
        let mut this = Self {
            state,
            services,
            chats: Vec::new(),
            started: 0,
            files: HashMap::new(),
            diffs: HashMap::new(),
            past: HashMap::new(),
            features: Features::default(),
            busy: HashSet::new(),
            usage: Vec::new(),
            models: None,
            selected: None,
            selected_bot: None,
            settings,
            collapsed: HashSet::new(),
            unfolded: HashSet::new(),
            missing_folders: HashSet::new(),
            project_panels: HashMap::new(),
            agents,
            watch: None,
            quick_open: None,
            clock: Task::ready(()),
            notice,
            panels: cx.new(|_| ResizableState::default()),
            focus,
            _subscriptions: subscriptions,
        };
        this.check_folders();
        this.read_past_sessions(this.known_folders(), cx);
        this.tab_changed(window, cx);
        this.start_clock(window, cx);
        // The window closes only once the user agrees to lose unsaved files.
        let workspace = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            workspace
                .update(cx, |this, cx| this.may_close_window(window, cx))
                .unwrap_or(true)
        });
        this
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = &self.services.state_path
            && let Err(error) = self.state.save(path)
        {
            self.notice = Some(error.to_string().into());
        }
        cx.notify();
    }

    fn notice(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice = Some(message.into());
        cx.notify();
    }

    fn adapter_path(&self) -> Option<&Path> {
        self.state.settings.adapter_path.as_deref()
    }

    /// The folder in which `owner`'s sessions run.
    fn folder(&self, owner: &Owner) -> Option<PathBuf> {
        match owner {
            Owner::Project(path) => Some(path.clone()),
            Owner::Bot(id) => self.state.bot(id).map(|bot| bot.folder.clone()),
        }
    }

    fn owner_name(&self, owner: &Owner) -> SharedString {
        match owner {
            Owner::Project(path) => state::Project {
                path: path.clone(),
                muted: false,
            }
            .name()
            .into(),
            Owner::Bot(id) => self
                .state
                .bot(id)
                .map(|bot| bot.name.clone())
                .unwrap_or_default()
                .into(),
        }
    }

    fn known_folders(&self) -> Vec<PathBuf> {
        let projects = self.state.projects.iter().map(|project| &project.path);
        let bots = self.state.bots.iter().map(|bot| &bot.folder);
        let folders: HashSet<_> = projects.chain(bots).cloned().collect();
        folders.into_iter().collect()
    }

    fn check_folders(&mut self) {
        self.missing_folders = self
            .known_folders()
            .into_iter()
            .filter(|folder| !folder.is_dir())
            .collect();
    }

    fn window_activated(&mut self, cx: &mut Context<Self>) {
        self.check_folders();
        self.mark_active_seen(cx);
        // A watcher sees no commit made in a repository above the project.
        if let Some(panels) = self
            .active_folder()
            .and_then(|it| self.project_panels.get(&it))
        {
            panels.git.update(cx, |git, cx| git.refresh(cx));
        }
        cx.notify();
    }

    fn toggle_left(&mut self, cx: &mut Context<Self>) {
        self.state.layout.left_visible = !self.state.layout.left_visible;
        self.save(cx);
    }

    /// The settings belong to no project, so nothing shows on their right.
    fn has_right_side(&self) -> bool {
        self.state.layout.left_tab != LeftTab::Settings
    }

    fn toggle_right(&mut self, cx: &mut Context<Self>) {
        if !self.has_right_side() {
            return;
        }
        self.state.layout.right_visible = !self.state.layout.right_visible;
        self.save(cx);
    }

    fn panels_resized(&mut self, cx: &mut Context<Self>) {
        let sizes = self.panels.read(cx).sizes().clone();
        let has_right_side = self.has_right_side();
        let layout = &mut self.state.layout;
        // A hidden panel keeps the width it had.
        if let Some(width) = sizes.get(LEFT).filter(|_| layout.left_visible) {
            layout.left_width = f32::from(*width);
        }
        if let Some(width) = sizes
            .get(RIGHT)
            .filter(|_| layout.right_visible && has_right_side)
        {
            layout.right_width = f32::from(*width);
        }
        self.save(cx);
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = &self.state.layout;
        let panels = h_resizable("workspace-panels")
            .with_state(&self.panels)
            .child(
                resizable_panel()
                    .visible(layout.left_visible)
                    .size(px(layout.left_width))
                    .size_range(px(200.)..px(600.))
                    .fixed()
                    .child(self.render_sidebar(cx)),
            )
            .child(
                resizable_panel()
                    .size_range(px(320.)..Pixels::MAX)
                    .child(self.render_center(cx)),
            )
            .child(
                resizable_panel()
                    .visible(layout.right_visible && self.has_right_side())
                    .size(px(layout.right_width))
                    .size_range(px(240.)..px(800.))
                    .fixed()
                    .child(self.render_right_panel(cx)),
            )
            .on_resize(
                cx.listener(|this, _: &Entity<ResizableState>, _, cx| this.panels_resized(cx)),
            );

        v_flex()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ToggleLeftPanel, _, cx| this.toggle_left(cx)))
            .on_action(cx.listener(|this, _: &ToggleRightPanel, _, cx| this.toggle_right(cx)))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                // Nothing closes while the settings hide the tabs.
                if let Some(index) = this.state.layout.active_tab
                    && this.active_tab().is_some()
                {
                    this.ask_close_tab(index, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Save, window, cx| {
                if let Some(file) = this.active_file() {
                    file.update(cx, |file, cx| file.save(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &OpenQuickly, window, cx| {
                this.toggle_quick_open(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RevealInTree, _, cx| this.reveal_active_file(cx)))
            .relative()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_left_rail(cx))
                    .child(div().flex_1().min_w_0().h_full().child(panels))
                    .children(self.has_right_side().then(|| self.render_right_rail(cx))),
            )
            .child(self.render_status_bar(cx))
            .children(self.quick_open.as_ref().map(|(view, _)| {
                deferred(
                    h_flex()
                        .absolute()
                        .top(px(60.))
                        .w_full()
                        .justify_center()
                        .child(view.clone()),
                )
            }))
    }
}
