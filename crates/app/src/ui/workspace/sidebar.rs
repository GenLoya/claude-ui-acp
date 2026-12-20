//! The left sidebar: bots, projects with their sessions, or reminders.

use std::{collections::HashSet, path::PathBuf};

use chrono::{DateTime, Local, Utc};
use domain::{
    attention::Unseen,
    chat::SessionState,
    state::{
        self, Bot, Layout, LeftTab, Owner, Project, Reminder, Schedule, Section, SettingsPage,
    },
};
use gpui::{
    AnyElement, App, Context, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
    px, rgb,
};
use gpui_component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
    spinner::Spinner,
    switch::Switch,
    v_flex,
};

use super::Workspace;
use crate::ui::{reminder_form::DAYS, settings_view::title};

const PAGES: [SettingsPage; 2] = [SettingsPage::Notifications, SettingsPage::ClaudeCode];

/// A longer list of sessions is cut short until the user asks for all.
const MAX_SESSIONS: usize = 6;

pub(super) struct SessionRow {
    pub(super) id: String,
    title: String,
    last_activity: Option<DateTime<Utc>>,
    state: SessionState,
    unseen: Unseen,
}

/// The sign of a session's state.
pub(super) fn state_icon(
    state: SessionState,
    unseen: Unseen,
    cx: &App,
) -> (&'static str, AnyElement) {
    let icon = |name: IconName, color| {
        Icon::new(name)
            .xsmall()
            .text_color(color)
            .into_any_element()
    };
    let theme = cx.theme();
    match state {
        SessionState::Idle => {
            let chat = Icon::new(gpui_kit_assets::IconName::MessageSquare);
            let chat = chat.xsmall().text_color(theme.muted_foreground);
            ("idle", chat.into_any_element())
        }
        SessionState::Working => ("working", Spinner::new().xsmall().into_any_element()),
        SessionState::NeedsYou => ("needs-you", icon(IconName::CircleAlert, theme.warning)),
        SessionState::Done if unseen.get().is_some() => {
            ("unseen", icon(IconName::CircleCheck, theme.success))
        }
        SessionState::Done => ("done", icon(IconName::Check, theme.muted_foreground)),
        SessionState::Failed => ("failed", icon(IconName::CircleX, theme.danger)),
    }
}

fn ago(then: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let minutes = (now - then).num_minutes().max(0);
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1440),
    }
}

fn describe(schedule: &Schedule) -> String {
    match schedule {
        Schedule::Once { at } => at.format("%-d %b %Y, %H:%M").to_string(),
        Schedule::Daily { time } => format!("Every day at {}", time.format("%H:%M")),
        Schedule::Weekly { days, time } => {
            let names: Vec<_> = DAYS
                .iter()
                .filter(|(day, _)| days.contains(day))
                .map(|(_, name)| *name)
                .collect();
            format!("{} at {}", names.join(", "), time.format("%H:%M"))
        }
    }
}

fn color(text: &str) -> Option<Hsla> {
    let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    Some(rgb(u32::from_str_radix(digits, 16).ok()?).into())
}

impl Workspace {
    /// Asks Claude Code for its history of `folders`.
    pub(super) fn read_past_sessions(&self, folders: Vec<PathBuf>, cx: &mut Context<Self>) {
        let folders: Vec<_> = folders
            .into_iter()
            .filter(|folder| folder.is_dir())
            .collect();
        if folders.is_empty() {
            return;
        }
        let sessions = self
            .services
            .claude
            .past_sessions(self.adapter_path(), folders);
        let sessions = cx.background_executor().spawn(sessions);
        cx.spawn(async move |this, cx| {
            let sessions = sessions.await;
            // The window is closing if this fails.
            let _ = this.update(cx, |this, cx| match sessions {
                Ok(history) => {
                    this.features = history.features;
                    this.past.extend(history.sessions);
                    cx.notify();
                }
                Err(failure) => {
                    eprintln!("cannot list past sessions: {failure}");
                    this.notice(
                        format!("Past sessions do not show: {}", failure.message),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    /// The running and past sessions of a project or bot, newest first.
    pub(super) fn session_rows(&self, owner: &Owner, cx: &App) -> Vec<SessionRow> {
        let of_bots: HashSet<&String> = self
            .state
            .bots
            .iter()
            .flat_map(|bot| bot.primary_session.iter().chain(&bot.older_sessions))
            .collect();
        let belongs = |id: &String| match owner {
            Owner::Project(_) => !of_bots.contains(id),
            Owner::Bot(bot) => self.state.bot(bot).is_some_and(|bot| {
                bot.primary_session.as_ref() == Some(id) || bot.older_sessions.contains(id)
            }),
        };
        let past = self.folder(owner).and_then(|folder| self.past.get(&folder));
        let mut rows: Vec<_> = past
            .into_iter()
            .flatten()
            .filter(|session| belongs(&session.id))
            .map(|session| SessionRow {
                id: session.id.clone(),
                title: session
                    .title
                    .clone()
                    .unwrap_or_else(|| "Untitled session".into()),
                last_activity: session.updated_at,
                state: SessionState::Idle,
                unseen: Unseen::default(),
            })
            .collect();
        // A session that does not run any more is not in the list as running.
        let running = self.chats.iter().filter(|chat| {
            chat.owner == *owner && (Self::is_running(chat, cx) || !Layout::is_unstarted(&chat.id))
        });
        for chat in running {
            let session = chat.session.read(cx);
            let known = rows.iter().position(|row| row.id == chat.id);
            let known = known.map(|index| rows.remove(index));
            let past = past.and_then(|past| past.iter().find(|it| it.id == chat.id));
            let title = session
                .title()
                .or_else(|| past?.title.as_deref())
                .or_else(|| session.first_message())
                .unwrap_or("New session")
                .to_owned();
            rows.push(SessionRow {
                id: chat.id.clone(),
                title,
                last_activity: session
                    .last_activity()
                    .or(known.and_then(|row| row.last_activity)),
                state: session.chat().state(),
                unseen: chat.unseen,
            });
        }
        // A new session without a time goes first.
        rows.sort_by_key(|row| {
            std::cmp::Reverse(row.last_activity.unwrap_or(DateTime::<Utc>::MAX_UTC))
        });
        rows
    }

    pub(super) fn session_title(&self, owner: &Owner, id: &str, cx: &App) -> String {
        self.session_rows(owner, cx)
            .into_iter()
            .find(|row| row.id == id)
            .map_or_else(|| "New session".into(), |row| row.title)
    }

    fn is_active(&self, id: &str) -> bool {
        matches!(
            self.active_tab(),
            Some(state::Tab::Chat { session_id, .. }) if session_id == id
        )
    }

    fn section(
        &self,
        title: &'static str,
        icon: gpui_kit_assets::IconName,
        cx: &Context<Self>,
    ) -> Div {
        h_flex()
            .gap_2()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(icon).xsmall())
            .child(div().flex_1().child(title))
    }

    fn row(&self, active: bool, cx: &Context<Self>) -> Div {
        h_flex()
            .gap_2()
            .px_2()
            .py_1()
            .min_w_0()
            .text_sm()
            .rounded(cx.theme().radius)
            .cursor_pointer()
            .when(active, |row| row.bg(cx.theme().sidebar_accent))
            .hover(|row| row.bg(cx.theme().sidebar_accent))
    }

    fn render_sessions(
        &self,
        owner: &Owner,
        rows: Vec<SessionRow>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let now = Utc::now();
        let unfolded = self.unfolded.contains(owner);
        let hidden = if unfolded {
            0
        } else {
            rows.len().saturating_sub(MAX_SESSIONS)
        };
        let shown = rows.len() - hidden;
        let folder_owner = owner.clone();
        v_flex()
            .pl_4()
            .children(rows.into_iter().take(shown).map(|row| {
                let (owner, id) = (owner.clone(), row.id.clone());
                let selector = format!("session-{}", row.id);
                let (name, icon) = if self.busy.contains(&row.id) {
                    ("busy", Spinner::new().xsmall().into_any_element())
                } else {
                    state_icon(row.state, row.unseen, cx)
                };
                let menu = self.session_items(&owner, &row.id, cx);
                let dropdown = menu.clone();
                let menu_id = SharedString::from(format!("session-menu-{}", row.id));
                let menu_selector = menu_id.to_string();
                let sign_selector = format!("{name}-{}", row.id);
                let sign = div()
                    .flex_none()
                    .debug_selector(move || sign_selector)
                    .child(icon);
                self.row(self.is_active(&row.id), cx)
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .child(sign)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(row.unseen.get().is_some(), |title| {
                                title.font_weight(gpui::FontWeight::SEMIBOLD)
                            })
                            .child(row.title),
                    )
                    .children(
                        row.last_activity
                            .map(|time| self.render_time(time, now, cx)),
                    )
                    .when(!Layout::is_unstarted(&row.id), |item| {
                        item.child(
                            div()
                                .debug_selector(move || menu_selector)
                                // Otherwise the click also opens the session.
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation()
                                })
                                .child(
                                    Button::new(menu_id)
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Ellipsis)
                                        .dropdown_menu(move |it, _, _| dropdown(it)),
                                ),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_chat(owner.clone(), id.clone(), window, cx);
                    }))
                    .context_menu(move |it, _, _| menu(it))
            }))
            .when(hidden > 0, |list| {
                list.child(
                    h_flex().child(
                        Button::new(SharedString::from(format!("more-{owner:?}")))
                            .link()
                            .xsmall()
                            .label(format!("Show {hidden} more"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.unfolded.insert(folder_owner.clone());
                                cx.notify();
                            })),
                    ),
                )
            })
    }

    fn render_time(
        &self,
        time: DateTime<Utc>,
        now: DateTime<Utc>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex_none()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(ago(time, now))
    }

    /// An item that toggles notifications, for the menus of projects and bots.
    fn mute_item(
        &self,
        owner: Owner,
        muted: bool,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu) -> PopupMenu + Clone + use<> {
        let this = cx.weak_entity();
        move |menu| {
            let (this, owner) = (this.clone(), owner.clone());
            menu.item(
                PopupMenuItem::new("Mute notifications")
                    .checked(muted)
                    .on_click(move |_, _, cx| {
                        // The window is closing if this fails.
                        let _ = this.update(cx, |this, cx| this.toggle_muted(&owner, cx));
                    }),
            )
        }
    }

    fn render_project(&self, project: &Project, cx: &Context<Self>) -> impl IntoElement {
        let owner = Owner::Project(project.path.clone());
        let name = project.name();
        let rows = self.session_rows(&owner, cx);
        let needs_you = rows.iter().any(|row| row.state == SessionState::NeedsYou);
        let missing = self.missing_folders.contains(&project.path);
        let open = !self.collapsed.contains(&owner);
        let selected = self.active_folder().as_ref() == Some(&project.path);
        let muted_color = cx.theme().muted_foreground;
        let mute = self.mute_item(owner.clone(), project.muted, cx);
        let (this, menu_project) = (cx.weak_entity(), project.clone());
        let (clicked, started, removed) = (owner.clone(), owner.clone(), project.clone());
        let path = project.path.clone();
        let [project_id, sign_id, new_id, warning_id, remove_id] = [
            "project",
            "project-needs-you",
            "new-session",
            "missing",
            "remove-missing",
        ]
        .map(|part| format!("{part}-{name}"));
        let chevron = if open {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        v_flex()
            .child(
                self.row(false, cx)
                    .id(SharedString::from(format!("project-{}", path.display())))
                    .debug_selector(move || project_id)
                    .child(Icon::new(chevron).xsmall().text_color(muted_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(selected, |name| {
                                name.font_weight(gpui::FontWeight::SEMIBOLD)
                            })
                            .child(name),
                    )
                    .when(needs_you, |row| {
                        row.child(
                            div().debug_selector(move || sign_id).child(
                                Icon::new(IconName::CircleAlert)
                                    .xsmall()
                                    .text_color(cx.theme().warning),
                            ),
                        )
                    })
                    .when(!missing, |row| {
                        row.child(
                            div().debug_selector(move || new_id).child(
                                Button::new(SharedString::from(format!("new-{}", path.display())))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Plus)
                                    .tooltip("New session")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.new_chat(started.clone(), window, cx);
                                    })),
                            ),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !this.collapsed.remove(&clicked) {
                            this.collapsed.insert(clicked.clone());
                        }
                        if let Owner::Project(path) = &clicked {
                            this.selected = Some(path.clone());
                        }
                        this.update_active_project(window, cx);
                        cx.notify();
                    }))
                    .context_menu(move |menu, _, _| {
                        let (this, project) = (this.clone(), menu_project.clone());
                        mute(menu).item(PopupMenuItem::new("Remove project…").on_click(
                            move |_, window, cx| {
                                // The window is closing if this fails.
                                let _ = this.update(cx, |this, cx| {
                                    this.ask_remove_project(&project, window, cx);
                                });
                            },
                        ))
                    }),
            )
            .when(missing, |item| {
                item.child(
                    h_flex()
                        .debug_selector(move || warning_id)
                        .pl_6()
                        .gap_2()
                        .text_xs()
                        .text_color(cx.theme().warning)
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child("The folder does not exist"),
                        )
                        .child(
                            div().flex_none().debug_selector(move || remove_id).child(
                                Button::new(SharedString::from(format!(
                                    "remove-{}",
                                    removed.path.display()
                                )))
                                .link()
                                .xsmall()
                                .label("Remove")
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.ask_remove_project(&removed, window, cx);
                                    },
                                )),
                            ),
                        ),
                )
            })
            .when(open, |item| {
                item.child(self.render_sessions(&owner, rows, cx))
            })
    }

    fn render_avatar(&self, bot: &Bot, cx: &Context<Self>) -> impl IntoElement {
        let avatar = bot.avatar.as_deref().unwrap_or_default();
        let color = color(avatar);
        let text = match color {
            None if !avatar.is_empty() => avatar.chars().take(2).collect(),
            _ => bot.name.chars().take(1).collect::<String>().to_uppercase(),
        };
        h_flex()
            .flex_none()
            .size(px(28.))
            .justify_center()
            .rounded_full()
            .bg(color.unwrap_or(cx.theme().muted))
            .when(color.is_some(), |avatar| avatar.text_color(gpui::white()))
            .child(text)
    }

    fn render_bot(&self, bot: &Bot, cx: &Context<Self>) -> impl IntoElement {
        let owner = Owner::Bot(bot.id.clone());
        let chat = self.chats.iter().rev().find(|chat| chat.owner == owner);
        let rows = self.session_rows(&owner, cx);
        let now = Utc::now();
        let last_activity = rows.first().and_then(|row| row.last_activity);
        let summary = chat
            .and_then(|chat| {
                chat.session
                    .read(cx)
                    .chat()
                    .last_agent_text()?
                    .lines()
                    .next()
            })
            .unwrap_or_else(|| bot.role_excerpt())
            .to_owned();
        // A bot has its avatar, so only a state worth telling adds a sign.
        let sign = chat.and_then(|chat| {
            let state = chat.session.read(cx).chat().state();
            (state != SessionState::Idle).then(|| state_icon(state, chat.unseen, cx))
        });
        // Also while a file of the bot shows, or nothing.
        let active = match self.active_tab() {
            Some(state::Tab::Chat { owner: of, .. }) => *of == owner,
            _ => {
                self.state.layout.section == Section::Bots
                    && self.selected_bot.as_ref() == Some(&bot.id)
            }
        };
        let (id, name) = (bot.id.clone(), bot.name.clone());
        let older: Vec<_> = rows
            .into_iter()
            .filter(|row| bot.older_sessions.contains(&row.id))
            .collect();
        let unfolded = self.unfolded.contains(&owner);
        let (older_count, older_owner) = (older.len(), owner.clone());
        let mute = self.mute_item(owner.clone(), bot.muted, cx);
        let current = bot.primary_session.as_ref();
        let current = current.map(|id| self.session_items(&owner, id, cx));
        let this = cx.weak_entity();
        let menu_id = bot.id.clone();
        let menu = move |menu: PopupMenu| {
            type Action = fn(&mut Workspace, &str, &mut gpui::Window, &mut Context<Workspace>);
            let item = |label: &'static str, action: Action| {
                let (this, id) = (this.clone(), menu_id.clone());
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    // The window is closing if this fails.
                    let _ = this.update(cx, |this, cx| action(this, &id, window, cx));
                })
            };
            let menu = menu
                .item(item("New chat", |this, id, window, cx| {
                    this.new_chat(Owner::Bot(id.to_owned()), window, cx);
                }))
                .item(item("Edit bot…", |this, id, window, cx| {
                    this.edit_bot(Some(id.to_owned()), window, cx);
                }));
            let menu = match &current {
                Some(current) => current(menu.separator()).separator(),
                None => menu,
            };
            mute(menu).item(item("Delete bot…", |this, id, window, cx| {
                this.ask_remove_bot(id, window, cx)
            }))
        };
        let dropdown = menu.clone();
        let bot_selector = format!("bot-{name}");
        let menu_selector = format!("bot-menu-{name}");
        v_flex()
            .child(
                self.row(active, cx)
                    .id(SharedString::from(format!("bot-{id}")))
                    .debug_selector(move || bot_selector)
                    .child(self.render_avatar(bot, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(div().flex_1().min_w_0().truncate().child(name))
                                    .children(sign.map(|(sign, icon)| {
                                        let selector = format!("{sign}-{id}");
                                        div().debug_selector(move || selector).child(icon)
                                    }))
                                    .children(
                                        last_activity.map(|time| self.render_time(time, now, cx)),
                                    ),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(summary),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(move || menu_selector)
                            // Otherwise the click also opens the bot.
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .child(
                                Button::new(SharedString::from(format!("bot-menu-{}", bot.id)))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Ellipsis)
                                    .dropdown_menu(move |it, _, _| dropdown(it)),
                            ),
                    )
                    .on_click(cx.listener({
                        let id = bot.id.clone();
                        move |this, _, window, cx| this.open_bot(&id, window, cx)
                    }))
                    .context_menu(move |it, _, _| menu(it)),
            )
            .when(older_count > 0 && !unfolded, |item| {
                item.child(
                    h_flex().pl_4().child(
                        Button::new(SharedString::from(format!("older-{}", bot.id)))
                            .link()
                            .xsmall()
                            .label(format!("Older chats ({older_count})"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.unfolded.insert(older_owner.clone());
                                cx.notify();
                            })),
                    ),
                )
            })
            .when(unfolded, |item| {
                item.child(self.render_sessions(&owner, older, cx))
            })
    }

    fn render_reminder(&self, reminder: &Reminder, cx: &Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let when = if reminder.is_completed() {
            format!("Completed · {}", describe(&reminder.schedule))
        } else {
            let next = reminder
                .next_fire
                .filter(|_| matches!(reminder.schedule, Schedule::Weekly { .. }));
            let next = next
                .map(|next| format!(" · next {}", next.with_timezone(&Local).format("%a %-d %b")));
            format!(
                "{}{}",
                describe(&reminder.schedule),
                next.unwrap_or_default()
            )
        };
        let title = reminder.title.clone();
        let (edited, switched, deleted) = (
            reminder.id.clone(),
            reminder.id.clone(),
            reminder.id.clone(),
        );
        let selector = format!("reminder-{title}");
        let (delete_title, delete_selector) = (title.clone(), format!("delete-{title}"));
        self.row(false, cx)
            .id(SharedString::from(format!("reminder-{}", reminder.id)))
            .debug_selector(move || selector)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(title))
                    .child(div().truncate().text_xs().text_color(muted).child(when)),
            )
            .child(
                div().debug_selector(move || delete_selector).child(
                    Button::new(SharedString::from(format!("delete-{}", reminder.id)))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip("Delete")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.ask_delete_reminder(deleted.clone(), &delete_title, window, cx);
                        })),
                ),
            )
            .child(
                div()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Switch::new(SharedString::from(format!("enable-{}", reminder.id)))
                            .small()
                            .checked(reminder.enabled && !reminder.is_completed())
                            .on_click(cx.listener(move |this, enabled: &bool, window, cx| {
                                this.enable_reminder(&switched, *enabled, window, cx);
                            })),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.edit_reminder(Some(edited.clone()), window, cx);
            }))
    }

    fn render_settings_page(&self, page: SettingsPage, cx: &Context<Self>) -> impl IntoElement {
        let name = title(page);
        self.row(self.state.layout.settings_page == page, cx)
            .id(name)
            .debug_selector(move || format!("settings-{name}"))
            .child(name)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state.layout.settings_page = page;
                this.settings
                    .update(cx, |settings, cx| settings.show(page, cx));
                this.save(cx);
            }))
    }

    pub(super) fn render_sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let add = |id: &'static str, tooltip: &'static str| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(IconName::Plus)
                .tooltip(tooltip)
        };
        let shown = |id: &'static str, button: Button| {
            div().debug_selector(move || id.into()).child(button)
        };
        let empty = |text: &'static str| {
            div()
                .px_2()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(text)
        };
        let needs_you = self.count(SessionState::NeedsYou, cx);
        let state = &self.state;
        let section = match state.layout.left_tab {
            LeftTab::Bots => v_flex()
                .gap_1()
                .child(
                    self.section("Bots", gpui_kit_assets::IconName::Bot, cx)
                        .child(shown(
                            "add-bot",
                            add("add-bot", "New bot").on_click(
                                cx.listener(|this, _, window, cx| this.edit_bot(None, window, cx)),
                            ),
                        )),
                )
                .when(state.bots.is_empty(), |list| {
                    list.child(empty("No bots yet"))
                })
                .children(state.bots.iter().map(|bot| self.render_bot(bot, cx))),
            LeftTab::Projects => v_flex()
                .gap_1()
                .child(
                    self.section("Projects", gpui_kit_assets::IconName::FolderBookmark, cx)
                        .when(needs_you > 0, |header| {
                            header.child(
                                div()
                                    .debug_selector(move || format!("need-you-{needs_you}"))
                                    .px_2()
                                    .rounded_full()
                                    .bg(cx.theme().warning)
                                    .text_color(cx.theme().background)
                                    .child(needs_you.to_string()),
                            )
                        })
                        .child(shown(
                            "add-project",
                            add("add-project", "Add project").on_click(
                                cx.listener(|this, _, window, cx| this.pick_project(window, cx)),
                            ),
                        )),
                )
                .when(state.projects.is_empty(), |list| {
                    list.child(empty("No projects yet"))
                })
                .children(
                    state
                        .projects
                        .iter()
                        .map(|project| self.render_project(project, cx)),
                ),
            LeftTab::Settings => v_flex()
                .gap_1()
                .child(self.section("Settings", gpui_kit_assets::IconName::Settings, cx))
                .children(PAGES.map(|page| self.render_settings_page(page, cx))),
            LeftTab::Reminders => v_flex()
                .gap_1()
                .child(
                    self.section("Reminders", gpui_kit_assets::IconName::Bell, cx)
                        .child(shown(
                            "add-reminder",
                            add("add-reminder", "New reminder").on_click(cx.listener(
                                |this, _, window, cx| this.edit_reminder(None, window, cx),
                            )),
                        )),
                )
                .when(state.reminders.is_empty(), |list| {
                    list.child(empty("No reminders yet"))
                })
                .children(
                    state
                        .reminders
                        .iter()
                        .map(|it| self.render_reminder(it, cx)),
                ),
        };
        v_flex()
            .id("sidebar")
            .debug_selector(|| "sidebar".into())
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .bg(cx.theme().sidebar)
            .child(section)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_times_and_schedules_in_few_words() {
        let time = |text: &str| text.parse::<DateTime<Utc>>().unwrap();
        let now = time("2026-12-19T12:00:00Z");
        for (then, text) in [
            ("2026-12-19T12:00:30Z", "now"),
            ("2026-12-19T11:01:00Z", "59m"),
            ("2026-12-18T12:01:00Z", "23h"),
            ("2026-12-10T12:00:00Z", "9d"),
        ] {
            assert_eq!(ago(time(then), now), text);
        }
        let days = vec![chrono::Weekday::Fri, chrono::Weekday::Mon];
        let weekly = Schedule::Weekly {
            days,
            time: "09:00:00".parse().unwrap(),
        };
        assert_eq!(describe(&weekly), "Mon, Fri at 09:00");
    }

    #[test]
    fn an_avatar_is_a_color_or_text() {
        assert_eq!(color("#ff0000"), Some(rgb(0xff0000).into()));
        assert_eq!(
            [color("🦀"), color("#zz0000"), color("#fff")],
            [None, None, None]
        );
    }
}
