//! The center tabs, and the sessions, files and diffs in them.

use std::path::{Path, PathBuf};

use domain::{
    attention::Unseen,
    chat::SessionState,
    options::OptionKind,
    state::{self, Layout, LeftTab, Owner, Section},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, prelude::FluentBuilder as _,
};
use gpui_component::{
    ActiveTheme as _, IconName, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    tab::{Tab, TabBar},
    v_flex,
};

use super::{OpenChat, OpenFile, Workspace, sidebar::state_icon};
use crate::{
    adapters::acp::Start,
    session::{Phase, Session, SessionEvent},
    ui::{
        chat::{ChatEvent, ChatView},
        diff_tab::DiffTab,
        file_tab::{FileEvent, FileTab},
        quick_open::{QuickOpen, QuickOpenEvent},
    },
};

/// A center tab being dragged to another position.
#[derive(Clone)]
struct DraggedTab {
    index: usize,
    label: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .text_sm()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .border_1()
            .border_color(cx.theme().border)
            .child(self.label.clone())
    }
}

/// Longer chat titles are cut short in their tab.
const MAX_LABEL: usize = 28;

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

impl Workspace {
    /// The tab that shows, so none while the settings are in its place.
    pub(super) fn active_tab(&self) -> Option<&state::Tab> {
        let layout = &self.state.layout;
        if layout.left_tab == LeftTab::Settings {
            return None;
        }
        layout.active_tab.and_then(|index| layout.tabs.get(index))
    }

    pub(super) fn chat(&self, id: &str) -> Option<&OpenChat> {
        self.chats.iter().find(|chat| chat.id == id)
    }

    pub(super) fn active_file(&self) -> Option<Entity<FileTab>> {
        let Some(state::Tab::File { path, .. }) = self.active_tab() else {
            return None;
        };
        self.files.get(path).map(|file| file.view.clone())
    }

    /// What a bot's sessions get in addition to Claude Code's own prompt.
    pub(super) fn role(&self, owner: &Owner) -> Option<String> {
        match owner {
            Owner::Project(_) => None,
            Owner::Bot(id) => self.state.bot(id).and_then(|bot| role(&bot.role_prompt)),
        }
    }

    /// Opens a new chat of a project or bot in a tab.
    pub fn new_chat(&mut self, owner: Owner, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder(&owner) else {
            return;
        };
        if !folder.is_dir() {
            self.check_folders();
            return self.notice(
                format!("The folder {} does not exist", folder.display()),
                cx,
            );
        }
        let model = match &owner {
            Owner::Project(_) => None,
            Owner::Bot(id) => self.state.bot(id).and_then(|bot| bot.model.clone()),
        };
        let start = Start::New {
            role: self.role(&owner),
            model,
        };
        let session = self
            .services
            .claude
            .open(self.adapter_path(), folder, start, cx);
        self.add_session(owner, session, window, cx);
    }

    /// Shows a new session in a tab.
    pub fn add_session(
        &mut self,
        owner: Owner,
        session: Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.started += 1;
        let id = Layout::unstarted_id(self.started);
        self.follow(id.clone(), owner.clone(), session, window, cx);
        self.open_tab(
            state::Tab::Chat {
                owner,
                session_id: id,
            },
            window,
            cx,
        );
    }

    fn follow(
        &mut self,
        id: String,
        owner: Owner,
        session: Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let login = self.services.claude.login_command(self.adapter_path());
        let view = cx.new(|cx| ChatView::new(session.clone(), login.into(), window, cx));
        let subscriptions = [
            cx.subscribe_in(&session, window, |this, session, event, window, cx| {
                this.session_event(session, event, window, cx);
            }),
            cx.subscribe_in(&view, window, |this, view, event, window, cx| match event {
                ChatEvent::OpenFile(path) => {
                    let project = view.read(cx).session().read(cx).cwd().to_owned();
                    this.open_file(project, path.clone(), window, cx);
                }
                ChatEvent::Retry => this.retry(view, window, cx),
            }),
        ];
        self.chats.push(OpenChat {
            id,
            owner,
            session,
            view,
            unseen: Unseen::default(),
            forked: false,
            _subscriptions: subscriptions,
        });
    }

    fn session_event(
        &mut self,
        session: &Entity<Session>,
        event: &SessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SessionEvent::StateChanged => {
                self.chat_started(session, cx);
                self.state_changed(session, window, cx);
                // A watcher does not see every change, such as one above the project.
                let folder = session.read(cx).cwd();
                if let Some(panels) = self.project_panels.get(folder) {
                    panels.git.update(cx, |git, cx| git.refresh_soon(cx));
                }
            }
            SessionEvent::Usage(windows) => self.usage.clone_from(windows),
            SessionEvent::Notice(message) => self.notice = Some(message.clone().into()),
            SessionEvent::Opened { .. } => {
                self.features = session.read(cx).features();
                let mut chats = self.chats.iter();
                if chats.any(|chat| chat.session == *session && chat.forked) {
                    self.chat_started(session, cx);
                }
            }
            SessionEvent::TitleChanged => self.remember(session, cx),
            SessionEvent::Broken => {}
            SessionEvent::Changed(_) => return,
        }
        let models = session
            .read(cx)
            .options()
            .iter()
            .find(|option| option.kind == OptionKind::Model);
        if let Some(models) = models {
            self.models = Some(models.clone());
        }
        cx.notify();
    }

    /// With its first message, a chat gets a place in Claude Code's history.
    fn chat_started(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        let Some(chat) = self.chats.iter_mut().find(|chat| chat.session == *session) else {
            return;
        };
        let Some(id) = session
            .read(cx)
            .id()
            .filter(|_| Layout::is_unstarted(&chat.id))
        else {
            return;
        };
        self.state.layout.chat_started(&chat.id, id);
        chat.id = id.to_owned();
        if let Owner::Bot(bot) = &chat.owner
            && let Some(bot) = self.state.bot_mut(bot)
        {
            bot.set_primary_session(id.to_owned());
        }
        self.save(cx);
    }

    /// Starts the adapter again after it failed or asked for a login.
    fn retry(&mut self, view: &Entity<ChatView>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.chats.iter().position(|chat| chat.view == *view) else {
            return;
        };
        let chat = &self.chats[index];
        let session = chat.session.read(cx);
        // The chat on screen only needs another connection.
        if session.id().is_some() && session.features().resume && !Layout::is_unstarted(&chat.id) {
            let start = Start::Reconnect {
                session_id: chat.id.clone(),
                role: self.role(&chat.owner),
            };
            let (claude, session) = (self.services.claude.clone(), chat.session.clone());
            return claude.reconnect(self.adapter_path(), &session, start, cx);
        }
        let chat = self.chats.remove(index);
        if Layout::is_unstarted(&chat.id) {
            let tab = state::Tab::Chat {
                owner: chat.owner.clone(),
                session_id: chat.id,
            };
            if let Some(index) = self.state.layout.tabs.iter().position(|open| *open == tab) {
                self.state.layout.close_tab(index);
            }
            self.new_chat(chat.owner, window, cx);
        } else {
            self.tab_changed(window, cx);
        }
    }

    /// Opens the chat of a past or running session.
    pub(super) fn open_chat(
        &mut self,
        owner: Owner,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_tab(state::Tab::Chat { owner, session_id }, window, cx);
    }

    /// Opens the bot's current chat, or its first one.
    pub(super) fn open_bot(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let owner = Owner::Bot(id.to_owned());
        let unstarted = self
            .chats
            .iter()
            .rev()
            .find(|chat| chat.owner == owner && Layout::is_unstarted(&chat.id))
            .map(|chat| chat.id.clone());
        let primary = self
            .state
            .bot(id)
            .and_then(|bot| bot.primary_session.clone());
        match unstarted.or(primary) {
            Some(session) => self.open_chat(owner, session, window, cx),
            None => self.new_chat(owner, window, cx),
        }
    }

    pub(super) fn open_file(
        &mut self,
        project: PathBuf,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // One file has one tab, also when two projects contain it.
        let open = self
            .state
            .layout
            .tabs
            .iter()
            .find(|tab| matches!(tab, state::Tab::File { path: open, .. } if *open == path));
        let tab = open.cloned().unwrap_or(state::Tab::File { project, path });
        self.open_tab(tab, window, cx);
    }

    pub(super) fn open_tab(
        &mut self,
        tab: state::Tab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A chat shows in its own section, with the sidebar that lists it.
        match tab.section() {
            Some(Section::Bots) => self.show_section(LeftTab::Bots, window, cx),
            Some(Section::Projects) => self.show_section(LeftTab::Projects, window, cx),
            None => self.leave_settings(),
        }
        self.state.layout.open_tab(tab);
        self.tab_changed(window, cx);
        self.save(cx);
    }

    /// A file opens in the section that was there before.
    fn leave_settings(&mut self) {
        let layout = &mut self.state.layout;
        if layout.left_tab == LeftTab::Settings {
            layout.left_tab = match layout.section {
                Section::Bots => LeftTab::Bots,
                Section::Projects => LeftTab::Projects,
            };
        }
    }

    pub(super) fn activate_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.layout.activate_tab(index);
        self.tab_changed(window, cx);
        self.save(cx);
    }

    /// Makes what the active tab shows, drops what no tab shows any more, and
    /// puts the focus in the active tab.
    pub(super) fn tab_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_closed(cx);
        self.remember_selection();
        match self.active_tab().cloned() {
            Some(state::Tab::Chat { owner, session_id }) => {
                if self.chat(&session_id).is_none() {
                    self.resume(owner, session_id, window, cx);
                }
            }
            Some(state::Tab::File { path, .. }) if !self.files.contains_key(&path) => {
                let view = cx.new(|cx| FileTab::new(path.clone(), window, cx));
                let subscription =
                    cx.subscribe_in(&view, window, |this, file, event, window, cx| {
                        let is_active = this.active_file().as_ref() == Some(file);
                        if matches!(event, FileEvent::Ready) && is_active {
                            this.focus_active_tab(window, cx);
                        }
                        cx.notify();
                    });
                self.files.insert(
                    path,
                    OpenFile {
                        view,
                        _subscription: subscription,
                    },
                );
            }
            Some(state::Tab::Diff {
                project,
                path,
                staged,
            }) => {
                let key = (project.clone(), path.clone(), staged);
                self.diffs
                    .entry(key)
                    .or_insert_with(|| cx.new(|cx| DiffTab::new(project, path, staged, cx)));
            }
            Some(state::Tab::File { .. }) | None => {}
        }
        self.mark_active_seen(cx);
        self.update_active_project(window, cx);
        self.focus_active_tab(window, cx);
        cx.notify();
    }

    /// What the active tab belongs to stays selected when the tab closes.
    fn remember_selection(&mut self) {
        let owner = match self.active_tab() {
            Some(state::Tab::Chat { owner, .. }) => owner.clone(),
            Some(state::Tab::File { project, .. } | state::Tab::Diff { project, .. }) => {
                Owner::Project(project.clone())
            }
            None => return,
        };
        match owner {
            Owner::Bot(id) => self.selected_bot = Some(id),
            Owner::Project(path) if self.state.projects.iter().any(|it| it.path == path) => {
                // A bot can work in the folder of a project.
                if self.state.layout.section == Section::Projects {
                    self.selected = Some(path);
                }
            }
            Owner::Project(_) => {}
        }
    }

    fn drop_closed(&mut self, cx: &Context<Self>) {
        // A session that stops stays in the list.
        for session in self
            .chats
            .iter()
            .map(|chat| chat.session.clone())
            .collect::<Vec<_>>()
        {
            self.remember(&session, cx);
        }
        // The other section keeps what its tabs show.
        let tabs: Vec<_> = self.state.layout.all_tabs().collect();
        self.files.retain(|path, _| {
            tabs.iter()
                .any(|tab| matches!(tab, state::Tab::File { path: open, .. } if open == path))
        });
        self.diffs.retain(|(project, path, staged), _| {
            let tab = state::Tab::Diff {
                project: project.clone(),
                path: path.clone(),
                staged: *staged,
            };
            tabs.contains(&&tab)
        });
        // Dropping a session stops its adapter. One that still works goes on
        // without a tab, and the others can be resumed.
        self.chats.retain(|chat| {
            let shown = tabs.iter().any(
                |tab| matches!(tab, state::Tab::Chat { session_id, .. } if *session_id == chat.id),
            );
            let state = chat.session.read(cx).chat().state();
            shown || matches!(state, SessionState::Working | SessionState::NeedsYou)
        });
    }

    fn resume(&mut self, owner: Owner, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder(&owner) else {
            return;
        };
        let start = Start::Resume {
            session_id: id.clone(),
            role: self.role(&owner),
        };
        let session = self
            .services
            .claude
            .open(self.adapter_path(), folder, start, cx);
        self.follow(id, owner, session, window, cx);
    }

    /// So that keys never go to a closed tab.
    pub(super) fn focus_active_tab(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state::Tab::Chat { session_id, .. }) = self.active_tab()
            && let Some(chat) = self.chat(session_id)
        {
            return chat
                .view
                .clone()
                .update(cx, |view, cx| view.focus_input(window, cx));
        }
        let focused = self
            .active_file()
            .is_some_and(|file| file.update(cx, |file, cx| file.focus(window, cx)));
        if !focused {
            window.focus(&self.focus, cx);
        }
    }

    /// Closes a tab, after asking about unsaved changes.
    pub(super) fn ask_close_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.state.layout.tabs.get(index).cloned() else {
            return;
        };
        let file = match &tab {
            state::Tab::File { path, .. } => self.files.get(path).map(|file| file.view.clone()),
            state::Tab::Chat { .. } | state::Tab::Diff { .. } => None,
        };
        // A file that the other section also has open loses nothing.
        let elsewhere = self.state.layout.hidden_tabs.contains(&tab);
        let Some(file) = file.filter(|file| file.read(cx).is_unsaved() && !elsewhere) else {
            return self.close_tab(&tab, window, cx);
        };
        let this = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let name = file_name(file.read(cx).path());
            let button = |id: &'static str, label| Button::new(id).label(label);
            let close = {
                let (this, tab) = (this.clone(), tab.clone());
                move |window: &mut Window, cx: &mut App| {
                    window.close_dialog(cx);
                    this.update(cx, |this, cx| this.close_tab(&tab, window, cx));
                }
            };
            let (save, saving) = (file.clone(), this.clone());
            let saved_tab = tab.clone();
            dialog.title(format!("Save the changes to {name}?")).footer(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        button("cancel", "Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        div().debug_selector(|| "discard-file".into()).child(
                            button("discard", "Don't save")
                                .on_click(move |_, window, cx| close(window, cx)),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "save-file".into()).child(
                            button("save", "Save")
                                .primary()
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let tab = saved_tab.clone();
                                    saving.update(cx, |_, cx| {
                                        // A file that cannot be saved stays open.
                                        cx.subscribe_in(
                                            &save,
                                            window,
                                            move |this, _, event, window, cx| {
                                                if matches!(event, FileEvent::Saved) {
                                                    this.close_tab(&tab, window, cx);
                                                }
                                            },
                                        )
                                        .detach();
                                    });
                                    save.update(cx, |file, cx| file.save(window, cx));
                                }),
                        ),
                    ),
            )
        });
    }

    fn close_tab(&mut self, tab: &state::Tab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.state.layout.tabs.iter().position(|open| open == tab) else {
            return;
        };
        self.state.layout.close_tab(index);
        self.tab_changed(window, cx);
        self.save(cx);
    }

    pub(super) fn unsaved_files(&self, cx: &App) -> usize {
        self.files
            .values()
            .filter(|file| file.view.read(cx).is_unsaved())
            .count()
    }

    fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        self.state.layout.move_tab(from, to);
        self.save(cx);
    }

    pub(super) fn toggle_quick_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_open.take().is_some() {
            return self.focus_active_tab(window, cx);
        }
        let Some(folder) = self.active_folder() else {
            return self.notice("Open a project to find its files", cx);
        };
        let view = cx.new(|cx| QuickOpen::new(folder.clone(), window, cx));
        let subscription = cx.subscribe_in(&view, window, move |this, _, event, window, cx| {
            this.quick_open = None;
            match event {
                QuickOpenEvent::Open(path) => {
                    this.open_file(folder.clone(), path.clone(), window, cx);
                }
                QuickOpenEvent::Close => this.focus_active_tab(window, cx),
            }
            cx.notify();
        });
        self.quick_open = Some((view, subscription));
        cx.notify();
    }

    fn tab_label(&self, tab: &state::Tab, cx: &App) -> SharedString {
        match tab {
            state::Tab::Chat { owner, session_id } => {
                let title = match owner {
                    Owner::Bot(_) => self.owner_name(owner).to_string(),
                    Owner::Project(_) => self.session_title(owner, session_id, cx),
                };
                match title.char_indices().nth(MAX_LABEL) {
                    Some((end, _)) => format!("{}…", &title[..end]).into(),
                    None => title.into(),
                }
            }
            state::Tab::File { path, .. } => file_name(path).into(),
            state::Tab::Diff { path, staged, .. } => {
                let kind = if *staged { "staged" } else { "changes" };
                format!("{} ({kind})", file_name(path)).into()
            }
        }
    }

    fn render_tab_sign(&self, tab: &state::Tab, cx: &App) -> Option<(&'static str, AnyElement)> {
        match tab {
            state::Tab::Chat { session_id, .. } => {
                // A restored tab has no session until it is opened.
                let Some(chat) = self.chat(session_id) else {
                    return Some(state_icon(SessionState::Idle, Unseen::default(), cx));
                };
                let session = chat.session.read(cx).chat();
                let (name, icon) = state_icon(session.state(), chat.unseen, cx);
                let subagents = session.running_subagents();
                let sign = h_flex().gap_1().child(icon).when(subagents > 0, |sign| {
                    sign.child(
                        div()
                            .debug_selector(move || format!("subagents-{subagents}"))
                            .text_xs()
                            .child(subagents.to_string()),
                    )
                });
                Some((name, sign.into_any_element()))
            }
            state::Tab::File { path, .. } => {
                let unsaved = self.files.get(path)?.view.read(cx).is_unsaved();
                let dot = div().size_2().rounded_full().bg(cx.theme().foreground);
                unsaved.then(|| ("unsaved", dot.into_any_element()))
            }
            state::Tab::Diff { .. } => None,
        }
    }

    fn render_tab(&self, index: usize, tab: &state::Tab, cx: &Context<Self>) -> Tab {
        let label = self.tab_label(tab, cx);
        Tab::new()
            .when_some(self.render_tab_sign(tab, cx), |tab, (name, icon)| {
                tab.prefix(
                    div()
                        .pl_2()
                        .debug_selector(move || format!("{name}-{index}"))
                        .child(icon),
                )
            })
            .label(label.clone())
            .debug_selector(move || format!("tab-{index}"))
            .suffix(
                div()
                    .pr_1()
                    .debug_selector(move || format!("close-tab-{index}"))
                    .child(
                        Button::new(("close-tab", index))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip("Close tab")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                // Otherwise the click also activates the tab.
                                cx.stop_propagation();
                                this.ask_close_tab(index, window, cx);
                            })),
                    ),
            )
            .on_drag(DraggedTab { index, label }, |tab, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| tab.clone())
            })
            .drag_over::<DraggedTab>(|style, _, _, cx| style.bg(cx.theme().drop_target))
            .on_drop(cx.listener(move |this, tab: &DraggedTab, _, cx| {
                this.move_tab(tab.index, index, cx);
            }))
    }

    fn render_tab_content(&self, cx: &Context<Self>) -> AnyElement {
        let view = match self.active_tab() {
            Some(state::Tab::Chat { session_id, .. }) => self
                .chat(session_id)
                .map(|chat| chat.view.clone().into_any_element()),
            Some(state::Tab::File { path, .. }) => self
                .files
                .get(path)
                .map(|file| file.view.clone().into_any_element()),
            Some(state::Tab::Diff {
                project,
                path,
                staged,
            }) => self
                .diffs
                .get(&(project.clone(), path.clone(), *staged))
                .map(|diff| diff.clone().into_any_element()),
            None => None,
        };
        view.unwrap_or_else(|| {
            let state = &self.state;
            let text = match state.layout.section {
                Section::Bots if state.bots.is_empty() => "Add a bot to get started",
                Section::Bots => "Open a bot to chat with it",
                Section::Projects if state.projects.is_empty() => "Add a project to get started",
                Section::Projects => "Open a session, or start a new one",
            };
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element()
        })
    }

    pub(super) fn render_center(&self, cx: &Context<Self>) -> impl IntoElement {
        let layout = &self.state.layout;
        let center = v_flex().debug_selector(|| "center".into()).size_full();
        if layout.left_tab == LeftTab::Settings {
            return center.child(self.settings.clone());
        }
        center
            .child(
                TabBar::new("center-tabs")
                    .w_full()
                    .children(
                        layout
                            .tabs
                            .iter()
                            .enumerate()
                            .map(|(ix, tab)| self.render_tab(ix, tab, cx)),
                    )
                    .when_some(layout.active_tab, |bar, index| bar.selected_index(index))
                    .on_click(cx.listener(|this, index: &usize, window, cx| {
                        this.activate_tab(*index, window, cx);
                    })),
            )
            .child(div().flex_1().min_h_0().child(self.render_tab_content(cx)))
    }

    /// Whether a session can take messages.
    pub(super) fn is_running(chat: &OpenChat, cx: &App) -> bool {
        matches!(chat.session.read(cx).phase(), Phase::Opening | Phase::Open)
    }
}

/// An empty prompt would replace nothing, so it is not sent.
fn role(prompt: &str) -> Option<String> {
    Some(prompt.trim().to_owned()).filter(|prompt| !prompt.is_empty())
}
