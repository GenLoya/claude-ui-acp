//! The dialog that renames a session.

use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window,
};
use gpui_component::{
    input::{Input, InputState},
    v_flex,
};

use super::dialogs::{Form, error_line, field};

type Save = Box<dyn Fn(String, &mut Window, &mut App)>;

pub struct RenameForm {
    title: Entity<InputState>,
    error: Option<SharedString>,
    save: Save,
}

impl RenameForm {
    pub fn new(
        title: String,
        save: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx).default_value(title));
        title.update(cx, |title, cx| title.focus(window, cx));
        Self {
            title,
            error: None,
            save: Box::new(save),
        }
    }
}

impl Form for RenameForm {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let title = self.title.read(cx).value().trim().to_owned();
        if title.is_empty() {
            self.error = Some("Write a title".into());
            cx.notify();
            return false;
        }
        (self.save)(title, window, cx);
        true
    }
}

impl Render for RenameForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .debug_selector(|| "rename-form".into())
            .gap_3()
            .child(field("Title", Input::new(&self.title), cx))
            .child(error_line(self.error.as_ref(), cx))
    }
}
