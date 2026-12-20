//! The pages of the Settings section. Each change applies at once.

use std::path::Path;

use domain::state::{Settings, SettingsPage};
use gpui::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _,
    input::{Input, InputEvent, InputState},
    switch::Switch,
    v_flex,
};

use super::dialogs::field;

/// The settings have these values now.
pub struct SettingsChanged(pub Settings);

pub struct SettingsView {
    settings: Settings,
    page: SettingsPage,
    adapter: Entity<InputState>,
    _subscription: Subscription,
}

impl EventEmitter<SettingsChanged> for SettingsView {}

impl SettingsView {
    pub fn new(
        settings: Settings,
        page: SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let path = settings.adapter_path.as_ref();
        let path = path.map(|path| path.display().to_string());
        let adapter = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(path.unwrap_or_default())
                .placeholder("claude-agent-acp from PATH, or else npx")
        });
        let subscription = cx.subscribe(&adapter, |this, adapter, event, cx| {
            if matches!(event, InputEvent::Change) {
                let path = adapter.read(cx).value().trim().to_owned();
                let path = Some(path).filter(|path| !path.is_empty());
                this.settings.adapter_path = path.map(Into::into);
                this.changed(cx);
            }
        });
        Self {
            settings,
            page,
            adapter,
            _subscription: subscription,
        }
    }

    pub fn show(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    fn changed(&self, cx: &mut Context<Self>) {
        cx.emit(SettingsChanged(self.settings.clone()));
        cx.notify();
    }

    fn render_notifications(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let switches = NOTIFICATIONS.map(|(id, label, choice)| {
            let checked = *choice(&mut self.settings);
            div().debug_selector(move || id.into()).child(
                Switch::new(id)
                    .checked(checked)
                    .label(label)
                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                        *choice(&mut this.settings) = *checked;
                        this.changed(cx);
                    })),
            )
        });
        v_flex()
            .gap_4()
            .child(field(
                "Notify me when",
                v_flex().gap_2().children(switches),
                cx,
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Mute a single project or bot from its menu in the sidebar."),
            )
            .into_any_element()
    }

    fn render_claude_code(&self, cx: &Context<Self>) -> AnyElement {
        let path = self.settings.adapter_path.as_deref();
        let missing = path.filter(|path| !is_command(path));
        v_flex()
            .gap_1()
            .child(field("Adapter", Input::new(&self.adapter), cx))
            .children(missing.map(|_| {
                div()
                    .debug_selector(|| "adapter-missing".into())
                    .text_xs()
                    .text_color(cx.theme().warning)
                    .child("There is no file at this path")
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        "The program that connects the app with Claude Code. Open sessions \
                         keep the one that they started with.",
                    ),
            )
            .into_any_element()
    }
}

/// A bare name is looked up in PATH when it runs.
fn is_command(path: &Path) -> bool {
    path.is_file() || path.components().count() == 1
}

/// The title of a page, in the sidebar and above the page.
pub fn title(page: SettingsPage) -> &'static str {
    match page {
        SettingsPage::Notifications => "Notifications",
        SettingsPage::ClaudeCode => "Claude Code",
    }
}

type Choice = fn(&mut Settings) -> &mut bool;

const NOTIFICATIONS: [(&str, &str, Choice); 3] = [
    ("notify-needs-you", "A session needs you", |settings| {
        &mut settings.notify_needs_you
    }),
    ("notify-done", "A session is done", |settings| {
        &mut settings.notify_done
    }),
    ("notify-failed", "A session failed", |settings| {
        &mut settings.notify_failed
    }),
];

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.page {
            SettingsPage::Notifications => self.render_notifications(cx),
            SettingsPage::ClaudeCode => self.render_claude_code(cx),
        };
        div()
            .id("settings-view")
            .debug_selector(|| "settings-view".into())
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .child(
                v_flex()
                    .max_w(px(640.))
                    .gap_4()
                    .child(div().text_lg().child(title(self.page)))
                    .child(page),
            )
    }
}
