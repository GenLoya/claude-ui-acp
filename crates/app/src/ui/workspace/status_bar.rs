//! The status bar: usage limits, running sessions and the last problem.

use chrono::{Local, Utc};
use domain::{
    chat::SessionState,
    usage::{UsageLevel, UsageWindow, countdown},
};
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px, relative,
};
use gpui_component::{
    ActiveTheme as _, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    status_bar::StatusBar,
    tooltip::Tooltip,
};

use super::Workspace;
use crate::session::Phase;

const METER_WIDTH: f32 = 36.;

impl Workspace {
    fn refresh_usage(&mut self, cx: &mut Context<Self>) {
        // The limits belong to the account, so any session can read them.
        let open = self
            .chats
            .iter()
            .find(|chat| *chat.session.read(cx).phase() == Phase::Open);
        match open {
            Some(chat) => chat.session.read(cx).refresh_usage(),
            None => self.notice("Open a session to read the usage limits", cx),
        }
    }

    fn render_usage(&self, cx: &Context<Self>) -> AnyElement {
        if self.usage.is_empty() {
            return div()
                .id("no-limits")
                .debug_selector(|| "no-limits".into())
                .child("Limits unavailable")
                .tooltip(|window, cx| {
                    Tooltip::new(
                        "Usage limits come from a claude.ai subscription login, \
                         and are read when a session opens",
                    )
                    .build(window, cx)
                })
                .into_any_element();
        }
        h_flex()
            .gap_4()
            .children(
                self.usage
                    .iter()
                    .map(|window| self.render_window(window, cx)),
            )
            .into_any_element()
    }

    fn render_window(&self, window: &UsageWindow, cx: &Context<Self>) -> impl IntoElement {
        let window = window.at(Utc::now());
        let color = match window.level {
            UsageLevel::Normal => cx.theme().primary,
            UsageLevel::Warning => cx.theme().warning,
            UsageLevel::Exhausted => cx.theme().danger,
        };
        let tooltip: SharedString = match window.resets_at {
            Some(reset) => {
                let reset = reset.with_timezone(&Local).format("%A %-d %B, %H:%M");
                format!("{} · resets on {reset}", window.label).into()
            }
            None => format!("{} · unknown until the next read", window.label).into(),
        };
        let percent = window.used_percent;
        let filled = percent.map_or(0., |percent| (percent as f32 / 100.).clamp(0., 1.));
        let selector = format!("usage-{}", window.id);
        h_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .gap_2()
            .tooltip(move |window, cx| {
                let text = tooltip.clone();
                Tooltip::element(move |_, _| {
                    div()
                        .debug_selector(|| "usage-tooltip".into())
                        .child(text.clone())
                })
                .build(window, cx)
            })
            .child(window.short_label().to_owned())
            .child(
                div()
                    .w(px(METER_WIDTH))
                    .h(px(4.))
                    .rounded_full()
                    .bg(cx.theme().muted)
                    .child(div().h_full().w(relative(filled)).rounded_full().bg(color)),
            )
            .child(percent.map_or("?".into(), |percent| format!("{percent:.0}%")))
            .children(window.resets_at.map(|reset| {
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(countdown(reset, Utc::now()))
            }))
    }

    pub(super) fn render_status_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let working = self.count(SessionState::Working, cx);
        let needs_you = self.count(SessionState::NeedsYou, cx);
        let button = |id: &'static str, icon, tooltip: &'static str| {
            Button::new(id).ghost().xsmall().icon(icon).tooltip(tooltip)
        };
        div().debug_selector(|| "status-bar".into()).child(
            StatusBar::new()
                .left(self.render_usage(cx))
                .left(
                    div().debug_selector(|| "refresh-usage".into()).child(
                        button(
                            "refresh-usage",
                            IconName::RefreshCw,
                            "Read the usage limits again",
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_usage(cx))),
                    ),
                )
                .when_some(self.notice.clone(), |bar, notice| {
                    bar.right(
                        div()
                            .id("notice")
                            .debug_selector(|| "notice".into())
                            .max_w(px(480.))
                            .truncate()
                            .cursor_pointer()
                            .text_color(cx.theme().danger)
                            .tooltip({
                                let notice = notice.clone();
                                move |window, cx| Tooltip::new(notice.clone()).build(window, cx)
                            })
                            .child(notice)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notice = None;
                                cx.notify();
                            })),
                    )
                })
                .when(working > 0, |bar| bar.right(format!("{working} working")))
                .when(needs_you > 0, |bar| {
                    let text = if needs_you == 1 {
                        "needs you"
                    } else {
                        "need you"
                    };
                    bar.right(
                        div()
                            .text_color(cx.theme().warning)
                            .child(format!("{needs_you} {text}")),
                    )
                })
                .right(div().debug_selector(|| "settings".into()).child(
                    button("settings", IconName::Settings, "Settings").on_click(
                        cx.listener(|this, _, window, cx| this.edit_settings(window, cx)),
                    ),
                )),
        )
    }
}
