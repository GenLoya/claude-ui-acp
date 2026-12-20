//! The dialog that creates and edits reminders.

use chrono::{Local, NaiveDate, NaiveTime, TimeDelta, Weekday};
use domain::{
    reminder::ReminderDraft,
    state::{Owner, Reminder, Schedule},
};
use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div,
    prelude::FluentBuilder as _,
};
use gpui_component::{
    Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};

use super::dialogs::{Form, error_line, field};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Once,
    Daily,
    Weekly,
}

const KINDS: [(Kind, &str); 3] = [
    (Kind::Once, "Once"),
    (Kind::Daily, "Every day"),
    (Kind::Weekly, "Weekly"),
];

pub const DAYS: [(Weekday, &str); 7] = [
    (Weekday::Mon, "Mon"),
    (Weekday::Tue, "Tue"),
    (Weekday::Wed, "Wed"),
    (Weekday::Thu, "Thu"),
    (Weekday::Fri, "Fri"),
    (Weekday::Sat, "Sat"),
    (Weekday::Sun, "Sun"),
];

/// A project or bot that a reminder can open, with its name.
pub type Link = (Owner, SharedString);

type Save = Box<dyn Fn(ReminderDraft, &mut Window, &mut App) -> Result<(), String>>;

pub struct ReminderForm {
    title: Entity<InputState>,
    message: Entity<InputState>,
    date: Entity<InputState>,
    time: Entity<InputState>,
    kind: Kind,
    days: Vec<Weekday>,
    link: Option<Owner>,
    links: Vec<Link>,
    error: Option<SharedString>,
    save: Save,
}

impl ReminderForm {
    pub fn new(
        reminder: Option<&Reminder>,
        links: Vec<Link>,
        save: impl Fn(ReminderDraft, &mut Window, &mut App) -> Result<(), String> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let soon = Local::now().naive_local() + TimeDelta::hours(1);
        let (kind, date, time, days) = match reminder.map(|reminder| &reminder.schedule) {
            None => (Kind::Once, soon.date(), soon.time(), Vec::new()),
            Some(Schedule::Once { at }) => (Kind::Once, at.date(), at.time(), Vec::new()),
            Some(Schedule::Daily { time }) => (Kind::Daily, soon.date(), *time, Vec::new()),
            Some(Schedule::Weekly { days, time }) => {
                (Kind::Weekly, soon.date(), *time, days.clone())
            }
        };
        let mut input = |value: String, placeholder: &'static str| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(value)
                    .placeholder(placeholder)
            })
        };
        let title = input(
            reminder.map(|it| it.title.clone()).unwrap_or_default(),
            "Stand-up",
        );
        let message = input(
            reminder
                .and_then(|it| it.message.clone())
                .unwrap_or_default(),
            "Optional",
        );
        let date = input(date.format("%Y-%m-%d").to_string(), "2027-01-31");
        let time = input(time.format("%H:%M").to_string(), "09:00");
        title.update(cx, |title, cx| title.focus(window, cx));
        Self {
            title,
            message,
            date,
            time,
            kind,
            days,
            link: reminder.and_then(|reminder| reminder.link.clone()),
            links,
            error: None,
            save: Box::new(save),
        }
    }

    fn draft(&self, cx: &App) -> Result<ReminderDraft, String> {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let time = NaiveTime::parse_from_str(&text(&self.time), "%H:%M")
            .map_err(|_| "Write the time as hours and minutes, such as 09:00")?;
        let schedule = match self.kind {
            Kind::Once => {
                let date = NaiveDate::parse_from_str(&text(&self.date), "%Y-%m-%d")
                    .map_err(|_| "Write the date as year, month and day, such as 2027-01-31")?;
                Schedule::Once {
                    at: date.and_time(time),
                }
            }
            Kind::Daily => Schedule::Daily { time },
            Kind::Weekly => Schedule::Weekly {
                days: self.days.clone(),
                time,
            },
        };
        Ok(ReminderDraft {
            title: text(&self.title),
            message: Some(text(&self.message)),
            link: self.link.clone(),
            schedule,
        })
    }

    fn toggle_day(&mut self, day: Weekday, cx: &mut Context<Self>) {
        if self.days.contains(&day) {
            self.days.retain(|chosen| *chosen != day);
        } else {
            self.days.push(day);
        }
        cx.notify();
    }
}

impl Form for ReminderForm {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let saved = self
            .draft(cx)
            .and_then(|draft| (self.save)(draft, window, cx));
        self.error = saved.err().map(Into::into);
        cx.notify();
        self.error.is_none()
    }
}

impl Render for ReminderForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let linked = self
            .links
            .iter()
            .find(|(owner, _)| Some(owner) == self.link.as_ref());
        let link_name = linked.map_or("Nothing".into(), |(_, name)| name.clone());
        let (links, form) = (self.links.clone(), cx.weak_entity());
        let link = Button::new("link")
            .small()
            .label(link_name)
            .dropdown_menu(move |menu, _, _| {
                let choices = [(None, SharedString::from("Nothing"))].into_iter().chain(
                    links
                        .iter()
                        .map(|(owner, name)| (Some(owner.clone()), name.clone())),
                );
                choices.fold(menu, |menu, (owner, name)| {
                    let form = form.clone();
                    menu.item(PopupMenuItem::new(name).on_click(move |_, _, cx| {
                        // The form is gone when its dialog was closed.
                        let _ = form.update(cx, |form, cx| {
                            form.link = owner.clone();
                            cx.notify();
                        });
                    }))
                })
            });
        v_flex()
            .debug_selector(|| "reminder-form".into())
            .gap_3()
            .child(field("Title", Input::new(&self.title), cx))
            .child(field("Message", Input::new(&self.message), cx))
            .child(field(
                "Repeat",
                h_flex().gap_1().children(KINDS.map(|(kind, name)| {
                    Button::new(name)
                        .small()
                        .ghost()
                        .label(name)
                        .selected(self.kind == kind)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.kind = kind;
                            cx.notify();
                        }))
                })),
                cx,
            ))
            .when(self.kind == Kind::Weekly, |form| {
                form.child(h_flex().gap_1().children(DAYS.map(|(day, name)| {
                    Button::new(name)
                        .xsmall()
                        .ghost()
                        .label(name)
                        .selected(self.days.contains(&day))
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_day(day, cx)))
                })))
            })
            .child(
                h_flex()
                    .gap_3()
                    .when(self.kind == Kind::Once, |row| {
                        row.child(
                            div()
                                .flex_1()
                                .child(field("Date", Input::new(&self.date), cx)),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .child(field("Time", Input::new(&self.time), cx)),
                    ),
            )
            .child(field("Opens", h_flex().child(link), cx))
            .child(error_line(self.error.as_ref(), cx))
    }
}
