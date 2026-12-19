//! The main window: left sidebar, center tabs, right panel and status bar.

use std::path::PathBuf;

use domain::{
    chat::SessionState,
    state::{self, AppState, Owner, RightTab},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyBinding, ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, actions, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    resizable::{ResizableState, h_resizable, resizable_panel},
    spinner::Spinner,
    status_bar::StatusBar,
    tab::{Tab, TabBar},
    v_flex,
};

use super::chat::{ChatEvent, ChatView};
use crate::session::{Session, SessionEvent};

actions!(workspace, [ToggleLeftPanel, ToggleRightPanel, CloseTab]);

/// A keystroke with the platform's main modifier: Cmd on macOS, else Ctrl.
macro_rules! secondary {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
    };
}

const KEY_CONTEXT: &str = "Workspace";

/// Positions of the side panels in the resizable group.
const LEFT: usize = 0;
const RIGHT: usize = 2;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(secondary!("b"), ToggleLeftPanel, Some(KEY_CONTEXT)),
        KeyBinding::new(secondary!("alt-b"), ToggleRightPanel, Some(KEY_CONTEXT)),
        KeyBinding::new(secondary!("w"), CloseTab, Some(KEY_CONTEXT)),
    ]);
}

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

fn tab_label(tab: &state::Tab) -> SharedString {
    match tab {
        state::Tab::Chat { .. } => "Chat".into(),
        state::Tab::File { path, .. } | state::Tab::Diff { path, .. } => {
            path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned().into()
        }
    }
}

/// A session that runs in this window, with or without a tab.
struct OpenChat {
    session: Entity<Session>,
    view: Entity<ChatView>,
    _subscriptions: [Subscription; 2],
}

pub struct Workspace {
    state: AppState,
    chats: Vec<OpenChat>,
    /// Where `state` is saved. `None` keeps it in memory only.
    path: Option<PathBuf>,
    /// A problem with the state file, shown in the status bar.
    notice: Option<SharedString>,
    panels: Entity<ResizableState>,
    focus: FocusHandle,
}

impl Workspace {
    pub fn new(
        mut state: AppState,
        path: Option<PathBuf>,
        notice: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        state.layout.drop_missing_files(|path| path.is_file());
        let focus = cx.focus_handle();
        // Key bindings only reach the workspace while focus is inside it.
        window.focus(&focus, cx);
        let panels = cx.new(|_| ResizableState::default());
        Self { state, chats: Vec::new(), path, notice, panels, focus }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = &self.path {
            self.notice = self.state.save(path).err().map(|error| error.to_string().into());
        }
        cx.notify();
    }

    /// Shows `session` in a tab as soon as the adapter has opened it.
    pub fn add_session(
        &mut self,
        owner: Owner,
        session: Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.new(|cx| ChatView::new(session.clone(), window, cx));
        let subscriptions = [
            cx.subscribe_in(&session, window, move |this, _, event, window, cx| match event {
                SessionEvent::Opened { id } => {
                    let tab = state::Tab::Chat { owner: owner.clone(), session_id: id.clone() };
                    this.open_tab(tab, window, cx);
                }
                SessionEvent::StateChanged => cx.notify(),
                SessionEvent::Notice(message) | SessionEvent::Failed(message) => {
                    this.notice = Some(message.clone().into());
                    cx.notify();
                }
                SessionEvent::Changed(_) => {}
            }),
            cx.subscribe_in(&view, window, |this, view, event, window, cx| {
                let ChatEvent::OpenFile(path) = event;
                let project = view.read(cx).session().read(cx).cwd().to_owned();
                this.open_tab(state::Tab::File { project, path: path.clone() }, window, cx);
            }),
        ];
        self.chats.push(OpenChat { session, view, _subscriptions: subscriptions });
    }

    fn chat(&self, session_id: &str, cx: &App) -> Option<&OpenChat> {
        self.chats.iter().find(|chat| chat.session.read(cx).id() == Some(session_id))
    }

    /// Puts the focus in the active tab, so that keys never go to a closed one.
    fn focus_active_tab(&self, window: &mut Window, cx: &mut Context<Self>) {
        let layout = &self.state.layout;
        let chat = match layout.active_tab.and_then(|index| layout.tabs.get(index)) {
            Some(state::Tab::Chat { session_id, .. }) => self.chat(session_id, cx),
            _ => None,
        };
        match chat.map(|chat| chat.view.clone()) {
            Some(view) => view.update(cx, |view, cx| view.focus_input(window, cx)),
            None => window.focus(&self.focus, cx),
        }
    }

    fn open_tab(&mut self, tab: state::Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.state.layout.open_tab(tab);
        self.focus_active_tab(window, cx);
        self.save(cx);
    }

    fn toggle_left(&mut self, cx: &mut Context<Self>) {
        self.state.layout.left_visible = !self.state.layout.left_visible;
        self.save(cx);
    }

    fn toggle_right(&mut self, cx: &mut Context<Self>) {
        self.state.layout.right_visible = !self.state.layout.right_visible;
        self.save(cx);
    }

    fn activate_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.state.layout.activate_tab(index);
        self.focus_active_tab(window, cx);
        self.save(cx);
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.state.layout.close_tab(index);
        self.focus_active_tab(window, cx);
        self.save(cx);
    }

    fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        self.state.layout.move_tab(from, to);
        self.save(cx);
    }

    fn panels_resized(&mut self, cx: &mut Context<Self>) {
        let sizes = self.panels.read(cx).sizes().clone();
        let layout = &mut self.state.layout;
        // A hidden panel keeps the width it had.
        if let Some(width) = sizes.get(LEFT).filter(|_| layout.left_visible) {
            layout.left_width = f32::from(*width);
        }
        if let Some(width) = sizes.get(RIGHT).filter(|_| layout.right_visible) {
            layout.right_width = f32::from(*width);
        }
        self.save(cx);
    }

    fn render_sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let section = |title: &'static str, empty: &'static str| {
            v_flex()
                .gap_1()
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(title))
                .child(div().text_sm().child(empty))
        };
        v_flex()
            .debug_selector(|| "sidebar".into())
            .size_full()
            .p_3()
            .gap_4()
            .bg(cx.theme().sidebar)
            .child(section("Bots", "No bots yet"))
            .child(section("Projects", "No projects yet"))
    }

    fn render_tab(&self, index: usize, tab: &state::Tab, cx: &Context<Self>) -> Tab {
        let label = tab_label(tab);
        let state = match tab {
            state::Tab::Chat { session_id, .. } => self
                .chat(session_id, cx)
                .map_or(SessionState::Idle, |chat| chat.session.read(cx).chat().state()),
            state::Tab::File { .. } | state::Tab::Diff { .. } => SessionState::Idle,
        };
        let sign = match state {
            SessionState::Working => Some(("working", Spinner::new().xsmall().into_any_element())),
            SessionState::NeedsYou => Some((
                "needs-you",
                Icon::new(IconName::CircleAlert)
                    .xsmall()
                    .text_color(cx.theme().warning)
                    .into_any_element(),
            )),
            SessionState::Idle | SessionState::Done | SessionState::Failed => None,
        };
        Tab::new()
            .when_some(sign, |tab, (name, icon)| {
                tab.prefix(
                    div().pl_2().debug_selector(|| format!("{name}-{index}")).child(icon),
                )
            })
            .label(label.clone())
            .debug_selector(|| format!("tab-{index}"))
            .suffix(
                div().pr_1().debug_selector(|| format!("close-tab-{index}")).child(
                    Button::new(("close-tab", index))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip("Close tab")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            // Otherwise the click also activates the tab.
                            cx.stop_propagation();
                            this.close_tab(index, window, cx);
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

    /// The active tab's content. Past sessions and the editor are not built yet.
    fn render_tab_content(&self, cx: &Context<Self>) -> AnyElement {
        let layout = &self.state.layout;
        let tab = layout.active_tab.and_then(|index| layout.tabs.get(index));
        if let Some(state::Tab::Chat { session_id, .. }) = tab
            && let Some(chat) = self.chat(session_id, cx)
        {
            return chat.view.clone().into_any_element();
        }
        let text: SharedString = match tab {
            None => "Add a project to get started".into(),
            Some(state::Tab::Chat { session_id, .. }) => format!("Session {session_id}").into(),
            Some(state::Tab::File { path, .. } | state::Tab::Diff { path, .. }) => path.display().to_string().into(),
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .text_color(cx.theme().muted_foreground)
            .child(text)
            .into_any_element()
    }

    fn render_center(&self, cx: &Context<Self>) -> impl IntoElement {
        let toggle = |id: &'static str, icon, tooltip: &'static str, shown| {
            Button::new(id).ghost().small().icon(icon).tooltip(tooltip).selected(shown)
        };
        let layout = &self.state.layout;
        v_flex()
            .debug_selector(|| "center".into())
            .size_full()
            .child(
                TabBar::new("center-tabs")
                    .w_full()
                    .children(
                        layout.tabs.iter().enumerate().map(|(ix, tab)| self.render_tab(ix, tab, cx)),
                    )
                    .when_some(layout.active_tab, |bar, index| bar.selected_index(index))
                    .on_click(cx.listener(|this, index: &usize, window, cx| {
                        this.activate_tab(*index, window, cx);
                    }))
                    .prefix(h_flex().px_1().child(
                        toggle("toggle-left", IconName::PanelLeft, "Toggle sidebar", layout.left_visible)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_left(cx))),
                    ))
                    .suffix(h_flex().px_1().child(
                        toggle("toggle-right", IconName::PanelRight, "Toggle right panel", layout.right_visible)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_right(cx))),
                    )),
            )
            .child(div().flex_1().min_h_0().child(self.render_tab_content(cx)))
    }

    fn render_right_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        const TABS: [(RightTab, &str); 2] = [(RightTab::Git, "Git"), (RightTab::Files, "Files")];
        let selected = TABS.iter().position(|(tab, _)| *tab == self.state.layout.right_tab);
        v_flex()
            .debug_selector(|| "right-panel".into())
            .size_full()
            .child(
                TabBar::new("right-tabs")
                    .w_full()
                    .children(TABS.map(|(_, label)| Tab::new().label(label)))
                    .when_some(selected, |bar, index| bar.selected_index(index))
                    .on_click(cx.listener(|this, index: &usize, _, cx| {
                        this.state.layout.right_tab = TABS[*index].0;
                        this.save(cx);
                    })),
            )
            .child(
                div()
                    .p_3()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("No active project"),
            )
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
                resizable_panel().size_range(px(320.)..Pixels::MAX).child(self.render_center(cx)),
            )
            .child(
                resizable_panel()
                    .visible(layout.right_visible)
                    .size(px(layout.right_width))
                    .size_range(px(240.)..px(800.))
                    .fixed()
                    .child(self.render_right_panel(cx)),
            )
            .on_resize(cx.listener(|this, _: &Entity<ResizableState>, _, cx| this.panels_resized(cx)));

        v_flex()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ToggleLeftPanel, _, cx| this.toggle_left(cx)))
            .on_action(cx.listener(|this, _: &ToggleRightPanel, _, cx| this.toggle_right(cx)))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                if let Some(index) = this.state.layout.active_tab {
                    this.close_tab(index, window, cx);
                }
            }))
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(div().flex_1().min_h_0().child(panels))
            .child(
                div().debug_selector(|| "status-bar".into()).child(
                    StatusBar::new().left("Limits unavailable").when_some(
                        self.notice.clone(),
                        |bar, notice| {
                            bar.right(div().text_color(cx.theme().danger).child(notice))
                        },
                    ),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use domain::chat::{ToolUpdate, TurnEnd, Update};
    use futures::channel::mpsc::unbounded;
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, size};

    use super::*;
    use crate::adapters::acp::Event;

    const WIDTH: f32 = 1400.;

    fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        open_with(AppState::default(), None, cx)
    }

    fn open_with(
        state: AppState,
        path: Option<PathBuf>,
        cx: &mut TestAppContext,
    ) -> (Entity<Workspace>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            bind_keys(cx);
        });
        let (workspace, cx) = cx.add_window_view(|window, cx| {
            Workspace::new(state, path, None, window, cx)
        });
        cx.simulate_resize(size(px(WIDTH), px(800.)));
        settle(cx);
        (workspace, cx)
    }

    /// Draws until the panel sizes measured in one frame have reached the next.
    fn settle(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
    }

    fn width(cx: &mut VisualTestContext, selector: &'static str) -> Option<f32> {
        cx.debug_bounds(selector).map(|bounds| f32::from(bounds.size.width))
    }

    #[gpui::test]
    fn toggling_a_panel_gives_its_space_to_the_center(cx: &mut TestAppContext) {
        let (_, cx) = open(cx);
        assert_eq!(width(cx, "sidebar"), Some(300.));
        assert_eq!(width(cx, "right-panel"), Some(380.));
        assert_eq!(width(cx, "center"), Some(WIDTH - 680.));
        assert_eq!(width(cx, "status-bar"), Some(WIDTH));

        cx.simulate_keystrokes(secondary!("b"));
        settle(cx);
        assert_eq!(width(cx, "sidebar"), None);
        assert_eq!(width(cx, "center"), Some(WIDTH - 380.));

        cx.simulate_keystrokes(secondary!("alt-b"));
        settle(cx);
        assert_eq!(width(cx, "right-panel"), None);
        assert_eq!(width(cx, "center"), Some(WIDTH));

        cx.simulate_keystrokes(secondary!("b"));
        cx.simulate_keystrokes(secondary!("alt-b"));
        settle(cx);
        assert_eq!(width(cx, "sidebar"), Some(300.));
        assert_eq!(width(cx, "center"), Some(WIDTH - 680.));
    }

    #[gpui::test]
    fn dragging_a_divider_resizes_and_records_the_width(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);

        let none = Modifiers::default();
        cx.simulate_mouse_down(point(px(300.), px(400.)), MouseButton::Left, none);
        for x in [310., 350., 400.] {
            cx.simulate_mouse_move(point(px(x), px(400.)), MouseButton::Left, none);
            settle(cx);
        }
        cx.simulate_mouse_up(point(px(400.), px(400.)), MouseButton::Left, none);
        settle(cx);

        assert_eq!(width(cx, "sidebar"), Some(400.));
        assert_eq!(width(cx, "center"), Some(WIDTH - 780.));
        let layout = workspace.read_with(cx, |workspace, _| workspace.state.layout.clone());
        assert_eq!((layout.left_width, layout.right_width), (400., 380.));
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let center = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_click(center, Modifiers::default());
        settle(cx);
    }

    #[gpui::test]
    fn tabs_activate_reorder_close_and_survive_a_restart(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let state_path = dir.path().join("state.json");
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, name).unwrap();
            state::Tab::File { project: dir.path().into(), path }
        };
        let (a, b) = (file("a.txt"), file("b.txt"));
        let chat =
            state::Tab::Chat { owner: Owner::Project(dir.path().into()), session_id: "s1".into() };
        let mut state = AppState::default();
        for tab in [&a, &b, &chat] {
            state.layout.open_tab(tab.clone());
        }
        let saved = || AppState::load(&state_path).unwrap().layout;
        let (_, cx) = open_with(state, Some(state_path.clone()), cx);

        click(cx, "tab-0");
        assert_eq!(saved().active_tab, Some(0));

        // Drag the first tab onto the last one.
        let none = Modifiers::default();
        let [from, to] = ["tab-0", "tab-2"].map(|tab| cx.debug_bounds(tab).unwrap().center());
        cx.simulate_mouse_down(from, MouseButton::Left, none);
        cx.simulate_mouse_move(from + point(px(10.), px(0.)), MouseButton::Left, none);
        settle(cx);
        cx.simulate_mouse_move(to, MouseButton::Left, none);
        settle(cx);
        cx.simulate_mouse_up(to, MouseButton::Left, none);
        settle(cx);
        assert_eq!(saved().tabs, [b.clone(), chat.clone(), a.clone()]);
        assert_eq!(saved().active_tab, Some(2));

        // A restart after `b.txt` was deleted.
        std::fs::remove_file(dir.path().join("b.txt")).unwrap();
        let restored = AppState::load(&state_path).unwrap();
        let (workspace, cx) =
            cx.add_window_view(|window, cx| Workspace::new(restored, Some(state_path.clone()), None, window, cx));
        cx.simulate_resize(size(px(WIDTH), px(800.)));
        settle(cx);
        let layout = workspace.read_with(cx, |workspace, _| workspace.state.layout.clone());
        assert_eq!(layout.tabs, [chat.clone(), a.clone()]);
        assert_eq!(layout.active_tab, Some(1));

        // Closing an inactive tab does not activate it first.
        click(cx, "close-tab-0");
        assert_eq!((saved().tabs, saved().active_tab), (vec![a], Some(0)));
        cx.simulate_keystrokes(secondary!("w"));
        settle(cx);
        assert!(saved().tabs.is_empty());
    }

    #[gpui::test]
    fn a_session_gets_a_tab_that_shows_when_it_works(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        let (events, receiver) = unbounded();
        let (commands, _) = unbounded();
        let session = cx.new(|cx| Session::new("/work".into(), commands, receiver, cx));
        let owner = Owner::Project("/work".into());
        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.add_session(owner.clone(), session, window, cx);
            });
        });
        let send = |event, cx: &mut VisualTestContext| {
            events.unbounded_send(event).unwrap();
            settle(cx);
        };

        send(Event::Opened { session_id: "s1".into() }, cx);
        assert!(cx.debug_bounds("tab-0").is_some());
        assert!(cx.debug_bounds("working-0").is_none());

        send(Event::Chat(Update::PromptSent("hi".into())), cx);
        assert!(cx.debug_bounds("working-0").is_some());
        assert!(cx.debug_bounds("entry-0").is_some());

        let read = ToolUpdate {
            id: "t".into(),
            locations: Some(vec!["/work/a.rs".into()]),
            ..Default::default()
        };
        send(Event::Chat(Update::Tool(read)), cx);
        let request = Update::PermissionRequested {
            id: "p".into(),
            tool: ToolUpdate { id: "t".into(), ..Default::default() },
            options: Vec::new(),
        };
        send(Event::Chat(request), cx);
        assert!(cx.debug_bounds("needs-you-0").is_some());
        assert!(cx.debug_bounds("working-0").is_none());
        let answered = Update::PermissionAnswered { id: "p".into(), option: "yes".into() };
        send(Event::Chat(answered), cx);
        assert!(cx.debug_bounds("needs-you-0").is_none());
        assert!(cx.debug_bounds("working-0").is_some());
        send(Event::Chat(Update::TurnEnded(TurnEnd::Done)), cx);
        assert!(cx.debug_bounds("working-0").is_none());

        click(cx, "file-1-0");
        let layout = workspace.read_with(cx, |workspace, _| workspace.state.layout.clone());
        let chat = state::Tab::Chat { owner, session_id: "s1".into() };
        let file = state::Tab::File { project: "/work".into(), path: "/work/a.rs".into() };
        assert_eq!((layout.tabs, layout.active_tab), (vec![chat, file], Some(1)));

        // With the focus in the chat's input, the window's keys work before and after closing it.
        click(cx, "tab-0");
        cx.simulate_keystrokes(secondary!("w"));
        settle(cx);
        cx.simulate_keystrokes(secondary!("w"));
        settle(cx);
        let tabs = workspace.read_with(cx, |workspace, _| workspace.state.layout.tabs.len());
        assert_eq!(tabs, 0);
    }
}
