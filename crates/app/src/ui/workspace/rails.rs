//! The bars of icons at both edges, which choose what the side panels show.

use domain::{
    chat::SessionState,
    state::{LeftTab, Owner, RightTab},
};
use gpui::{
    App, ClickEvent, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, Selectable as _,
    button::{Button, ButtonVariants as _},
    v_flex,
};
use gpui_kit_assets::IconName;

use super::{Workspace, section};

pub(super) const RAIL_WIDTH: f32 = 44.;

/// A button that shows as selected, and as marked when something needs the user.
fn rail_button(
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    selected: bool,
    marked: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    div()
        .relative()
        .debug_selector(move || id.into())
        .child(
            Button::new(id)
                .ghost()
                .icon(Icon::new(icon).size_5())
                .tooltip(tooltip)
                .selected(selected)
                .on_click(on_click),
        )
        .when(marked, |button| {
            button.child(
                div()
                    .debug_selector(move || format!("{id}-needs-you"))
                    .absolute()
                    .top_1()
                    .right_1()
                    .size_2()
                    .rounded_full()
                    .bg(cx.theme().warning),
            )
        })
}

impl Workspace {
    /// A click on the icon of what already shows hides its panel.
    fn choose_left(&mut self, tab: LeftTab, window: &mut Window, cx: &mut Context<Self>) {
        let layout = &mut self.state.layout;
        layout.left_visible = !layout.left_visible || layout.left_tab != tab;
        self.show_section(tab, window, cx);
        self.save(cx);
    }

    /// Shows a section of the sidebar, with the tabs that it had.
    pub(super) fn show_section(
        &mut self,
        tab: LeftTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let layout = &mut self.state.layout;
        layout.left_tab = tab;
        if let Some(section) = section(tab).filter(|section| *section != layout.section) {
            layout.show(section);
            self.tab_changed(window, cx);
        }
    }

    fn choose_right(&mut self, tab: RightTab, cx: &mut Context<Self>) {
        let layout = &mut self.state.layout;
        layout.right_visible = !layout.right_visible || layout.right_tab != tab;
        layout.right_tab = tab;
        self.save(cx);
    }

    fn needs_you(&self, owned: impl Fn(&Owner) -> bool, cx: &App) -> bool {
        self.chats.iter().any(|chat| {
            owned(&chat.owner) && chat.session.read(cx).chat().state() == SessionState::NeedsYou
        })
    }

    fn rail(&self, cx: &Context<Self>) -> Div {
        v_flex()
            .flex_none()
            .w(px(RAIL_WIDTH))
            .h_full()
            .items_center()
            .py_2()
            .gap_2()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
    }

    pub(super) fn render_left_rail(&self, cx: &Context<Self>) -> impl IntoElement {
        let layout = &self.state.layout;
        let button = |id, icon, tooltip, tab: LeftTab, marked| {
            let selected = layout.left_visible && layout.left_tab == tab;
            let choose = cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.choose_left(tab, window, cx);
            });
            rail_button(id, icon, tooltip, selected, marked, choose, cx)
        };
        let bots = self.needs_you(|owner| matches!(owner, Owner::Bot(_)), cx);
        let projects = self.needs_you(|owner| matches!(owner, Owner::Project(_)), cx);
        let settings =
            cx.listener(|this, _: &ClickEvent, window, cx| this.edit_settings(window, cx));
        self.rail(cx)
            .debug_selector(|| "left-rail".into())
            .border_r_1()
            .child(button(
                "left-Bots",
                IconName::Bot,
                "Bots",
                LeftTab::Bots,
                bots,
            ))
            .child(button(
                "left-Projects",
                IconName::FolderBookmark,
                "Projects",
                LeftTab::Projects,
                projects,
            ))
            .child(button(
                "left-Reminders",
                IconName::Bell,
                "Reminders",
                LeftTab::Reminders,
                false,
            ))
            .child(div().flex_1())
            .child(rail_button(
                "settings",
                IconName::Settings,
                "Settings",
                false,
                false,
                settings,
                cx,
            ))
    }

    pub(super) fn render_right_rail(&self, cx: &Context<Self>) -> impl IntoElement {
        let layout = &self.state.layout;
        let button = |id, icon, tooltip, tab: RightTab| {
            let selected = layout.right_visible && layout.right_tab == tab;
            let choose = cx.listener(move |this, _: &ClickEvent, _, cx| this.choose_right(tab, cx));
            rail_button(id, icon, tooltip, selected, false, choose, cx)
        };
        self.rail(cx)
            .debug_selector(|| "right-rail".into())
            .border_l_1()
            .child(button(
                "right-Git",
                IconName::GitMerge,
                "Git",
                RightTab::Git,
            ))
            .child(button(
                "right-Files",
                IconName::Folder,
                "Files",
                RightTab::Files,
            ))
            .child(button(
                "right-Agents",
                IconName::Cpu,
                "Subagents",
                RightTab::Agents,
            ))
    }
}
