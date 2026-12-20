//! A form in which the agent asks the user, inside the chat.

use std::collections::{BTreeMap, HashMap};

use domain::form::{Field, Form, FormAnswer, FormChoice, Input as FieldInput, Kind};
use gpui::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    v_flex,
};

use crate::session::Session;

pub struct Question {
    session: Entity<Session>,
    form: Form,
    texts: HashMap<String, Entity<InputState>>,
    /// The inputs of the fields that are not text.
    picks: HashMap<String, FieldInput>,
    errors: BTreeMap<String, String>,
}

impl Question {
    pub fn new(
        session: Entity<Session>,
        form: Form,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (mut texts, mut picks) = (HashMap::new(), HashMap::new());
        for field in &form.fields {
            match (&field.kind, field.initial()) {
                (Kind::Unsupported, _) => {}
                (_, FieldInput::Text(text)) => {
                    let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
                    texts.insert(field.key.clone(), input);
                }
                (_, input) => {
                    picks.insert(field.key.clone(), input);
                }
            }
        }
        Self {
            session,
            form,
            texts,
            picks,
            errors: BTreeMap::new(),
        }
    }

    fn input(&self, field: &Field, cx: &Context<Self>) -> FieldInput {
        let text = self.texts.get(&field.key);
        let text = text.map(|text| FieldInput::Text(text.read(cx).value().to_string()));
        text.or_else(|| self.picks.get(&field.key).cloned())
            .unwrap_or_else(|| field.initial())
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        match self.form.check(|field| self.input(field, cx)) {
            Ok(values) => self.answer(FormAnswer::Sent(values), cx),
            Err(errors) => self.errors = errors,
        }
        cx.notify();
    }

    fn answer(&self, answer: FormAnswer, cx: &Context<Self>) {
        let id = self.form.id.clone();
        self.session.read(cx).answer_form(id, answer);
    }

    /// Picks `value`, or takes it back.
    fn pick(&mut self, key: &str, value: &str, several: bool, cx: &mut Context<Self>) {
        if let Some(FieldInput::Picks(picks)) = self.picks.get_mut(key) {
            if let Some(index) = picks.iter().position(|pick| pick == value) {
                picks.remove(index);
            } else {
                if !several {
                    picks.clear();
                }
                picks.push(value.to_owned());
            }
            cx.notify();
        }
    }

    fn render_choice(
        &self,
        field: &Field,
        choice: &FormChoice,
        several: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let picked = matches!(
            self.picks.get(&field.key),
            Some(FieldInput::Picks(picks)) if picks.contains(&choice.value)
        );
        let id = format!("pick-{}-{}", field.key, choice.value);
        let selector = id.clone();
        let (key, value) = (field.key.clone(), choice.value.clone());
        let theme = cx.theme();
        h_flex()
            .id(SharedString::from(id))
            .debug_selector(move || selector)
            .gap_2()
            .px_2()
            .py_1()
            .items_start()
            .rounded(theme.radius)
            .border_1()
            .border_color(if picked { theme.primary } else { theme.border })
            .cursor_pointer()
            .hover(|row| row.bg(theme.accent))
            .on_click(cx.listener(move |this, _, _, cx| this.pick(&key, &value, several, cx)))
            .child(
                div()
                    .flex_none()
                    .mt_1()
                    .size(px(14.))
                    .border_1()
                    .border_color(theme.muted_foreground)
                    .map(|mark| match several {
                        true => mark.rounded(px(3.)),
                        false => mark.rounded_full(),
                    })
                    .when(picked, |mark| {
                        mark.child(Icon::new(IconName::Check).size(px(12.)))
                    }),
            )
            .child(v_flex().min_w_0().child(choice.title.clone()).children(
                choice.description.clone().map(|text| {
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(text)
                }),
            ))
    }

    fn render_input(&self, field: &Field, cx: &Context<Self>) -> AnyElement {
        match &field.kind {
            Kind::Text { .. } | Kind::Number { .. } => div()
                .children(self.texts.get(&field.key).map(Input::new))
                .into_any_element(),
            Kind::One { choices, .. } | Kind::Many { choices, .. } => {
                let several = matches!(field.kind, Kind::Many { .. });
                let choices = choices
                    .iter()
                    .map(|choice| self.render_choice(field, choice, several, cx));
                v_flex().gap_1().children(choices).into_any_element()
            }
            Kind::Bool { .. } => {
                let picked = self.picks.get(&field.key).cloned();
                h_flex()
                    .gap_2()
                    .children([(true, "Yes"), (false, "No")].map(|(answer, label)| {
                        let id = format!("pick-{}-{label}", field.key);
                        let (selector, key) = (id.clone(), field.key.clone());
                        let chosen = picked == Some(FieldInput::Bool(Some(answer)));
                        div().debug_selector(move || selector).child(
                            Button::new(SharedString::from(id))
                                .small()
                                .label(label)
                                .when(chosen, |button| button.primary())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let input = FieldInput::Bool(Some(answer));
                                    this.picks.insert(key.clone(), input);
                                    cx.notify();
                                })),
                        )
                    }))
                    .into_any_element()
            }
            Kind::Unsupported => div()
                .text_color(cx.theme().muted_foreground)
                .child("This app does not support this field")
                .into_any_element(),
        }
    }

    fn render_field(&self, field: &Field, cx: &Context<Self>) -> impl IntoElement {
        let label = if field.required {
            format!("{} *", field.label())
        } else {
            field.label().to_owned()
        };
        let key = field.key.clone();
        v_flex()
            .debug_selector(move || format!("field-{key}"))
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(label),
            )
            .children(field.description.clone())
            .child(self.render_input(field, cx))
            .children(self.errors.get(&field.key).map(|error| {
                let key = field.key.clone();
                div()
                    .debug_selector(move || format!("error-{key}"))
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(error.clone())
            }))
    }
}

impl Render for Question {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.form.id.clone();
        let (skip_id, send_id) = (format!("skip-{id}"), format!("send-form-{id}"));
        v_flex()
            .debug_selector(move || format!("form-{id}"))
            .px_3()
            .py_2()
            .gap_3()
            .text_sm()
            .border_1()
            .border_color(cx.theme().warning)
            .rounded(cx.theme().radius)
            .child(self.form.message.clone())
            .children(
                self.form
                    .fields
                    .iter()
                    .map(|field| self.render_field(field, cx)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().debug_selector(move || send_id).child(
                            Button::new("send-form")
                                .small()
                                .primary()
                                .label("Send")
                                .on_click(cx.listener(|this, _, _, cx| this.send(cx))),
                        ),
                    )
                    .child(div().debug_selector(move || skip_id).child(
                        Button::new("skip-form").small().label("Skip").on_click(
                            cx.listener(|this, _, _, cx| this.answer(FormAnswer::Skipped, cx)),
                        ),
                    )),
            )
    }
}
