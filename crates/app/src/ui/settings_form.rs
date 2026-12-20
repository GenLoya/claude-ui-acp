//! The settings dialog.

use domain::state::Settings;
use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Window, div,
};
use gpui_component::{
    ActiveTheme as _,
    input::{Input, InputState},
    switch::Switch,
    v_flex,
};

use super::dialogs::{Form, field};

type Save = Box<dyn Fn(Settings, &mut Window, &mut App)>;

pub struct SettingsForm {
    settings: Settings,
    adapter: Entity<InputState>,
    save: Save,
}

impl SettingsForm {
    pub fn new(
        settings: Settings,
        save: impl Fn(Settings, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let path = settings
            .adapter_path
            .as_ref()
            .map(|path| path.display().to_string());
        let adapter = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(path.unwrap_or_default())
                .placeholder("claude-agent-acp from PATH, or else npx")
        });
        Self {
            settings,
            adapter,
            save: Box::new(save),
        }
    }
}

impl Form for SettingsForm {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let path = self.adapter.read(cx).value().trim().to_owned();
        self.settings.adapter_path = Some(path).filter(|path| !path.is_empty()).map(Into::into);
        (self.save)(self.settings.clone(), window, cx);
        true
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

impl Render for SettingsForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let switches = NOTIFICATIONS.map(|(id, label, choice)| {
            let checked = *choice(&mut self.settings);
            div().debug_selector(move || id.into()).child(
                Switch::new(id)
                    .checked(checked)
                    .label(label)
                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                        *choice(&mut this.settings) = *checked;
                        cx.notify();
                    })),
            )
        });
        v_flex()
            .debug_selector(|| "settings-form".into())
            .gap_3()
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
            .child(field(
                "Path of the Claude Code adapter",
                Input::new(&self.adapter),
                cx,
            ))
    }
}
