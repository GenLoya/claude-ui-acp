//! The parts of a chat that show what surrounds its messages: the output of
//! commands, compactions, answered forms and notices.

use std::ops::Range;

use domain::{
    chat::{Compaction, CompactionStatus, ToolCall, ToolStatus},
    form::{Form, FormAnswer},
};
use gpui::{
    App, ClipboardItem, Context, InteractiveElement as _, IntoElement,
    ListHorizontalSizingBehavior, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};

use super::{ChatView, MAX_BODY_HEIGHT, Row, status_icon};
use crate::adapters::acp::{AgentNotice, Severity};

impl ChatView {
    pub(super) fn render_output(
        &self,
        index: usize,
        tool: &ToolCall,
        row: &Row,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let lines = row.output.clone();
        let count = lines.len();
        let longest = (0..count).max_by_key(|line| lines[*line].len());
        let line_height = f32::from(cx.theme().mono_font_size) * 1.6;
        let id = tool.id.clone();
        let render_lines = move |range: Range<usize>, _: &mut Window, _: &mut App| {
            range
                .map(|line| {
                    div()
                        .h(px(line_height))
                        .whitespace_nowrap()
                        .child(lines.get(line).cloned().unwrap_or_default())
                })
                .collect::<Vec<_>>()
        };
        div()
            .debug_selector(move || format!("output-{index}-{count}"))
            .relative()
            .px_2()
            .py_1()
            .rounded(cx.theme().radius)
            .bg(cx.theme().secondary)
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(cx.theme().mono_font_size)
            .child(
                // Only the visible lines of a long output are drawn.
                uniform_list(("output", index), count, render_lines)
                    .h(px((count as f32 * line_height).min(MAX_BODY_HEIGHT)))
                    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                    .with_width_from_item(longest)
                    .track_scroll(&row.output_scroll),
            )
            .child(
                div().absolute().top_1().right_1().child(
                    Button::new(("copy-output", index))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Copy)
                        .tooltip("Copy the output")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let chat = this.session.read(cx).chat();
                            let output = chat.tool(&id).and_then(|tool| tool.output.as_ref());
                            if let Some(output) = output {
                                let text = output.text().to_owned();
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                            }
                        })),
                ),
            )
    }

    pub(super) fn render_compaction(
        &self,
        index: usize,
        compaction: &Compaction,
        row: &Row,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (status, title) = match compaction.status {
            CompactionStatus::Running => (ToolStatus::Running, "Compacting the context…"),
            CompactionStatus::Done => (ToolStatus::Done, "The context was compacted"),
            CompactionStatus::Failed => (ToolStatus::Failed, "The context was not compacted"),
            CompactionStatus::Cancelled => (ToolStatus::Cancelled, "The compaction was cancelled"),
        };
        let open = row.open.unwrap_or(false);
        let title = h_flex()
            .gap_2()
            .text_color(cx.theme().muted_foreground)
            .child(status_icon(status, cx))
            .child(title);
        let summary = row.text.as_ref();
        v_flex()
            .gap_2()
            .debug_selector(move || format!("compaction-{status:?}-{index}"))
            .child(self.render_header(index, summary.map(|_| open), title, cx))
            .children(compaction.error.clone().map(|error| {
                div()
                    .debug_selector(move || format!("compaction-error-{index}"))
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error)
            }))
            .children(summary.filter(|_| open).map(|text| {
                div()
                    .debug_selector(move || format!("body-{index}"))
                    .pl_3()
                    .border_l_2()
                    .border_color(cx.theme().border)
                    .text_sm()
                    .child(self.render_text(text, cx))
            }))
    }

    fn render_notice(
        &self,
        index: usize,
        notice: &AgentNotice,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let (name, icon, color) = match notice.severity {
            Severity::Info => ("info", IconName::Info, theme.info),
            Severity::Warning => ("warning", IconName::TriangleAlert, theme.warning),
            Severity::Error => ("error", IconName::CircleX, theme.danger),
        };
        h_flex()
            .debug_selector(move || format!("notice-{name}-{index}"))
            .items_start()
            .gap_2()
            .px_2()
            .py_1()
            .text_sm()
            .border_1()
            .border_color(color)
            .rounded(theme.radius)
            .child(Icon::new(icon).xsmall().mt_1().text_color(color))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(notice.title.clone())
                    .children(notice.description.clone().map(|text| {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(text)
                    })),
            )
            .child(
                div()
                    .debug_selector(move || format!("dismiss-{index}"))
                    .child(
                        Button::new(("dismiss", index))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip("Dismiss")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session
                                    .update(cx, |session, cx| session.dismiss_notice(index, cx));
                            })),
                    ),
            )
    }

    pub(super) fn render_notices(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let notices = self.session.read(cx).notices();
        (!notices.is_empty()).then(|| {
            v_flex()
                .id("notices")
                .flex_none()
                .max_h(px(160.))
                .overflow_y_scroll()
                .mx_3()
                .gap_1()
                .children(
                    notices
                        .iter()
                        .enumerate()
                        .map(|(index, notice)| self.render_notice(index, notice, cx)),
                )
        })
    }
}

/// A form that cannot be answered any more.
pub(super) fn render_answers(index: usize, form: &Form, cx: &App) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let (name, result) = match form.answer {
        FormAnswer::Skipped => ("skipped", Some("You skipped this")),
        FormAnswer::Cancelled => ("cancelled", Some("This was cancelled")),
        FormAnswer::Waiting | FormAnswer::Sent(_) => ("sent", None),
    };
    let answers = form
        .answers()
        .into_iter()
        .map(|(label, answer)| (label.to_owned(), answer));
    v_flex()
        .debug_selector(move || format!("answers-{name}-{index}"))
        .gap_1()
        .text_sm()
        .child(div().text_color(muted).child(form.message.clone()))
        .children(answers.map(|(label, answer)| {
            h_flex()
                .items_start()
                .gap_2()
                .child(div().flex_none().text_color(muted).child(label))
                .child(div().min_w_0().child(answer))
        }))
        .children(result.map(|result| div().text_color(muted).child(result)))
}
