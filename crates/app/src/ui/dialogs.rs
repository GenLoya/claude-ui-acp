//! Parts that the app's dialogs share.

use gpui::{
    App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, WindowExt as _, button::ButtonVariant, dialog::DialogButtonProps, v_flex,
};

/// Asks before `action`, which `ok` names.
pub fn confirm(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    ok: &'static str,
    window: &mut Window,
    cx: &mut App,
    action: impl Fn(&mut Window, &mut App) + 'static,
) {
    let (title, description) = (title.into(), description.into());
    let action = std::rc::Rc::new(action);
    window.open_alert_dialog(cx, move |alert, _, _| {
        let action = action.clone();
        alert
            .confirm()
            .title(title.clone())
            .description(description.clone())
            .ok_text(ok)
            .ok_variant(ButtonVariant::Danger)
            .show_cancel(true)
            .on_ok(move |_, window, cx| {
                action(window, cx);
                true
            })
    });
}

/// The content of a dialog that checks and saves what the user filled in.
pub trait Form: Render + Sized {
    /// Returns whether it was saved. If not, the form shows why.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool;
}

pub fn open_form<F: Form>(
    title: impl Into<SharedString>,
    form: Entity<F>,
    window: &mut Window,
    cx: &mut App,
) {
    let title = title.into();
    window.open_dialog(cx, move |dialog, _, _| {
        let form = form.clone();
        dialog
            .title(title.clone())
            .w(px(560.))
            // A click outside must not lose what was typed.
            .overlay_closable(false)
            .child(form.clone())
            .button_props(
                DialogButtonProps::default()
                    .ok_text("Save")
                    .show_cancel(true)
                    .on_ok(move |_, window, cx| form.update(cx, |form, cx| form.save(window, cx))),
            )
    });
}

pub fn field(label: &'static str, input: impl IntoElement, cx: &App) -> impl IntoElement {
    v_flex()
        .debug_selector(move || format!("field-{label}"))
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(input)
}

pub fn error_line(error: Option<&SharedString>, cx: &App) -> impl IntoElement + use<> {
    let color = cx.theme().danger;
    div().children(
        error
            .cloned()
            .map(|error| div().text_sm().text_color(color).child(error)),
    )
}
