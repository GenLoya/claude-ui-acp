//! The main window: left sidebar, center tabs, right panel and status bar.

use std::path::PathBuf;

use domain::state::{self, AppState, RightTab};
use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyBinding, ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, actions, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, IconName, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    resizable::{ResizableState, h_resizable, resizable_panel},
    status_bar::StatusBar,
    tab::{Tab, TabBar},
    v_flex,
};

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
        state::Tab::File { path, .. } => {
            path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned().into()
        }
    }
}

pub struct Workspace {
    state: AppState,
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
        Self { state, path, notice, panels: cx.new(|_| ResizableState::default()), focus }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = &self.path {
            self.notice = self.state.save(path).err().map(|error| error.to_string().into());
        }
        cx.notify();
    }

    fn toggle_left(&mut self, cx: &mut Context<Self>) {
        self.state.layout.left_visible = !self.state.layout.left_visible;
        self.save(cx);
    }

    fn toggle_right(&mut self, cx: &mut Context<Self>) {
        self.state.layout.right_visible = !self.state.layout.right_visible;
        self.save(cx);
    }

    fn activate_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        self.state.layout.activate_tab(index);
        self.save(cx);
    }

    fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        self.state.layout.close_tab(index);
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
        Tab::new()
            .label(label.clone())
            .debug_selector(|| format!("tab-{index}"))
            .suffix(
                div().pr_1().debug_selector(|| format!("close-tab-{index}")).child(
                    Button::new(("close-tab", index))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip("Close tab")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            // Otherwise the click also activates the tab.
                            cx.stop_propagation();
                            this.close_tab(index, cx);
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

    /// The active tab's content. The chat and editor views are not built yet.
    fn render_tab_content(&self) -> SharedString {
        let layout = &self.state.layout;
        match layout.active_tab.and_then(|index| layout.tabs.get(index)) {
            None => "Add a project to get started".into(),
            Some(state::Tab::Chat { session_id, .. }) => format!("Session {session_id}").into(),
            Some(state::Tab::File { path, .. }) => path.display().to_string().into(),
        }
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
                    .on_click(cx.listener(|this, index: &usize, _, cx| this.activate_tab(*index, cx)))
                    .prefix(h_flex().px_1().child(
                        toggle("toggle-left", IconName::PanelLeft, "Toggle sidebar", layout.left_visible)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_left(cx))),
                    ))
                    .suffix(h_flex().px_1().child(
                        toggle("toggle-right", IconName::PanelRight, "Toggle right panel", layout.right_visible)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_right(cx))),
                    )),
            )
            .child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.render_tab_content()),
            )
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
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                if let Some(index) = this.state.layout.active_tab {
                    this.close_tab(index, cx);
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
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, size};

    use domain::state::Owner;

    use super::*;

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
}
