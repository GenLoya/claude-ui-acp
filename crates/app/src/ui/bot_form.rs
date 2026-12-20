//! The dialog that creates and edits bots.

use domain::{bot::BotDraft, options::SessionOption, state::Bot};
use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Window, div,
};
use gpui_component::{
    IconName, Sizable as _,
    button::Button,
    h_flex,
    input::{Input, InputState, Textarea, TextareaState},
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};

use super::dialogs::{Form, error_line, field};

/// Handles a draft, and returns why it cannot be saved, if it cannot.
type Save = Box<dyn Fn(BotDraft, &mut Window, &mut gpui::App) -> Result<(), String>>;

pub struct BotForm {
    name: Entity<InputState>,
    folder: Entity<InputState>,
    role: Entity<TextareaState>,
    model: Entity<InputState>,
    avatar: Entity<InputState>,
    /// The models that a session has offered, if one was open.
    models: Option<SessionOption>,
    error: Option<SharedString>,
    save: Save,
}

impl BotForm {
    pub fn new(
        bot: Option<&Bot>,
        models: Option<SessionOption>,
        save: impl Fn(BotDraft, &mut Window, &mut gpui::App) -> Result<(), String> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = |value: String, placeholder: &'static str| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(value)
                    .placeholder(placeholder)
            })
        };
        let text = |value: Option<&String>| value.cloned().unwrap_or_default();
        let name = input(text(bot.map(|bot| &bot.name)), "Release notes");
        let folder = input(
            bot.map(|bot| bot.folder.display().to_string())
                .unwrap_or_default(),
            "The folder it works in",
        );
        let model = input(text(bot.and_then(|bot| bot.model.as_ref())), "Default");
        let avatar = input(
            text(bot.and_then(|bot| bot.avatar.as_ref())),
            "An emoji or a #color",
        );
        let role = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 12)
                .placeholder("What the bot does, and how")
                .default_value(text(bot.map(|bot| &bot.role_prompt)))
        });
        name.update(cx, |name, cx| name.focus(window, cx));
        Self {
            name,
            folder,
            role,
            model,
            avatar,
            models,
            error: None,
            save: Box::new(save),
        }
    }

    fn browse(&self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose the bot's folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = paths.await;
            // The form is gone when its dialog was closed.
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.first() else { return };
                    let path = path.display().to_string();
                    this.folder
                        .update(cx, |folder, cx| folder.set_value(path, window, cx));
                }
                Ok(Err(error)) => {
                    this.error = Some(format!("Cannot open the folder picker: {error}").into());
                    cx.notify();
                }
                Ok(Ok(None)) | Err(_) => {}
            });
        })
        .detach();
    }
}

impl Form for BotForm {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let draft = BotDraft {
            name: text(&self.name),
            folder: text(&self.folder).trim().into(),
            role_prompt: self.role.read(cx).value().to_string(),
            model: Some(text(&self.model)),
            avatar: Some(text(&self.avatar)),
        };
        self.error = (self.save)(draft, window, cx).err().map(Into::into);
        cx.notify();
        self.error.is_none()
    }
}

impl Render for BotForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.clone();
        let models = self.models.clone().map(|models| {
            Button::new("bot-models")
                .small()
                .icon(IconName::ChevronDown)
                .tooltip("Models")
                .dropdown_menu(move |menu, _, _| {
                    models.choices.iter().fold(menu, |menu, choice| {
                        let (model, value) = (model.clone(), choice.id.clone());
                        menu.item(PopupMenuItem::new(choice.name.clone()).on_click(
                            move |_, window, cx| {
                                let value = value.clone();
                                model.update(cx, |model, cx| model.set_value(value, window, cx));
                            },
                        ))
                    })
                })
        });
        v_flex()
            .debug_selector(|| "bot-form".into())
            .gap_3()
            .child(field("Name", Input::new(&self.name), cx))
            .child(field(
                "Folder",
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.folder)))
                    .child(
                        Button::new("browse")
                            .label("Browse…")
                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                    ),
                cx,
            ))
            .child(field("Role", Textarea::new(&self.role), cx))
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(
                        div().flex_1().child(field(
                            "Model",
                            h_flex()
                                .gap_1()
                                .child(div().flex_1().child(Input::new(&self.model)))
                                .children(models),
                            cx,
                        )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(field("Avatar", Input::new(&self.avatar), cx)),
                    ),
            )
            .child(error_line(self.error.as_ref(), cx))
    }
}
