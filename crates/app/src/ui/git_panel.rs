//! The Git tab of the right panel: changes, staging and commits of one folder.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, px, uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
    v_flex,
};

use super::dialogs::confirm;
use crate::adapters::git::{self, Change, ChangeKind, Status};

/// Changes on disk within this time are read together.
const DEBOUNCE: Duration = Duration::from_millis(300);

const ROW_HEIGHT: f32 = 28.;

pub enum GitEvent {
    OpenDiff { path: PathBuf, staged: bool },
}

enum Loaded {
    Loading,
    NotRepository,
    Failed(SharedString),
    Status(Status),
}

#[derive(Clone, Copy)]
enum Row {
    Header { staged: bool },
    Change { staged: bool, index: usize },
}

pub struct GitPanel {
    folder: PathBuf,
    loaded: Loaded,
    reading: bool,
    /// Something changed while reading.
    read_again: bool,
    scheduled: bool,
    /// A stage, unstage, discard or commit runs.
    working: bool,
    /// What git wrote when the last action failed.
    error: Option<SharedString>,
    message: Entity<TextareaState>,
    _subscription: Subscription,
}

impl EventEmitter<GitEvent> for GitPanel {}

impl GitPanel {
    pub fn new(folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .placeholder("Commit message")
        });
        let subscription =
            cx.subscribe_in(&message, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter {
                    secondary: true, ..
                } => this.commit(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            });
        let mut this = Self {
            folder,
            loaded: Loaded::Loading,
            reading: false,
            read_again: false,
            scheduled: false,
            working: false,
            error: None,
            message,
            _subscription: subscription,
        };
        this.refresh(cx);
        this
    }

    /// Reads the status soon, once for all the changes until then.
    pub fn refresh_soon(&mut self, cx: &mut Context<Self>) {
        if self.scheduled {
            return;
        }
        self.scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            // The panel is gone when its project was removed.
            let _ = this.update(cx, |this, cx| {
                this.scheduled = false;
                this.refresh(cx);
            });
        })
        .detach();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.reading {
            self.read_again = true;
            return;
        }
        self.reading = true;
        let folder = self.folder.clone();
        let status = cx.background_spawn(async move { git::status(&folder) });
        cx.spawn(async move |this, cx| {
            let status = status.await;
            // The panel is gone when its project was removed.
            let _ = this.update(cx, |this, cx| {
                this.reading = false;
                this.loaded = match status {
                    Ok(Some(status)) => Loaded::Status(status),
                    Ok(None) => Loaded::NotRepository,
                    Err(error) => Loaded::Failed(error.into()),
                };
                cx.notify();
                if std::mem::take(&mut this.read_again) {
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn status(&self) -> Option<&Status> {
        match &self.loaded {
            Loaded::Status(status) => Some(status),
            Loaded::Loading | Loaded::NotRepository | Loaded::Failed(_) => None,
        }
    }

    fn changes(&self, staged: bool) -> &[Change] {
        match self.status() {
            Some(status) if staged => &status.staged,
            Some(status) => &status.working,
            None => &[],
        }
    }

    /// Runs `action` in the repository's folder, then reads the status again.
    fn run(
        &mut self,
        action: impl FnOnce(&Path) -> Result<(), String> + Send + 'static,
        done: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.status().map(|status| status.root.clone()) else {
            return;
        };
        if self.working {
            return;
        }
        self.working = true;
        self.error = None;
        let result = cx.background_spawn(async move { action(&root) });
        cx.spawn_in(window, async move |this, cx| {
            let result = result.await;
            // The panel is gone when its project was removed.
            let _ = this.update_in(cx, |this, window, cx| {
                this.working = false;
                match result {
                    Ok(()) => done(this, window, cx),
                    Err(error) => this.error = Some(error.into()),
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Moves changes to the other list.
    fn move_changes(
        &mut self,
        changes: Vec<Change>,
        staged: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = move |root: &Path| match staged {
            true => git::unstage(root, &changes),
            false => git::stage(root, &changes),
        };
        self.run(action, |_, _, _| {}, window, cx);
    }

    fn ask_discard(&self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        let name = change.path.display();
        let (title, description) = match change.kind {
            ChangeKind::Untracked => (
                format!("Delete {name}?"),
                "The file is not in Git, so this cannot be undone.",
            ),
            _ => (
                format!("Discard the changes to {name}?"),
                "The file goes back to its staged or last committed state. This cannot be undone.",
            ),
        };
        let this = cx.entity();
        confirm(
            title,
            description,
            "Discard",
            window,
            cx,
            move |window, cx| {
                let change = change.clone();
                this.update(cx, |this, cx| {
                    this.run(
                        move |root| git::discard(root, &change),
                        |_, _, _| {},
                        window,
                        cx,
                    );
                });
            },
        );
    }

    fn can_commit(&self, cx: &Context<Self>) -> bool {
        !self.working
            && !self.changes(true).is_empty()
            && !self.message.read(cx).value().trim().is_empty()
    }

    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_commit(cx) {
            return;
        }
        let message = self.message.read(cx).value().to_string();
        let clear = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.message
                .update(cx, |message, cx| message.set_value("", window, cx));
        };
        self.run(move |root| git::commit(root, &message), clear, window, cx);
    }

    fn rows(&self) -> Vec<Row> {
        [true, false]
            .into_iter()
            .flat_map(|staged| {
                let changes = self.changes(staged).len();
                std::iter::once(Row::Header { staged })
                    .chain((0..changes).map(move |index| Row::Change { staged, index }))
            })
            .collect()
    }

    fn render_row(&self, row: Row, cx: &Context<Self>) -> AnyElement {
        match row {
            Row::Header { staged } => self.render_header(staged, cx).into_any_element(),
            Row::Change { staged, index } => match self.changes(staged).get(index) {
                Some(change) => self
                    .render_change(staged, index, change, cx)
                    .into_any_element(),
                None => div().into_any_element(),
            },
        }
    }

    fn render_header(&self, staged: bool, cx: &Context<Self>) -> impl IntoElement {
        let count = self.changes(staged).len();
        let (title, id, icon, tooltip) = match staged {
            true => ("Staged", "unstage-all", IconName::Minus, "Unstage all"),
            false => ("Changes", "stage-all", IconName::Plus, "Stage all"),
        };
        h_flex()
            .h(px(ROW_HEIGHT))
            .px_3()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .debug_selector(move || format!("{title}-{count}"))
            .child(div().flex_1().child(format!("{title} ({count})")))
            .when(count > 0, |header| {
                header.child(
                    div().debug_selector(move || id.into()).child(
                        Button::new(id)
                            .ghost()
                            .xsmall()
                            .icon(icon)
                            .tooltip(tooltip)
                            .disabled(self.working)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let changes = this.changes(staged).to_vec();
                                this.move_changes(changes, staged, window, cx);
                            })),
                    ),
                )
            })
    }

    fn render_change(
        &self,
        staged: bool,
        index: usize,
        change: &Change,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let (letter, color, kind) = match change.kind {
            ChangeKind::Modified => ("M", theme.warning, "Modified"),
            ChangeKind::Added => ("A", theme.success, "Added"),
            ChangeKind::Deleted => ("D", theme.danger, "Deleted"),
            ChangeKind::Renamed => ("R", theme.info, "Renamed"),
            ChangeKind::Untracked => ("U", theme.success, "Untracked"),
            ChangeKind::Conflicted => ("!", theme.danger, "Conflicted"),
        };
        let part = |part: Option<&std::ffi::OsStr>| {
            part.unwrap_or_default().to_string_lossy().into_owned()
        };
        let folder = part(change.path.parent().map(Path::as_os_str));
        let list = if staged { "staged" } else { "working" };
        let button = |name: &'static str, icon, tooltip: &'static str| {
            Button::new(SharedString::from(format!("{name}-{list}-{index}")))
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(tooltip)
                .disabled(self.working)
        };
        let (moved, discarded, opened) = (change.clone(), change.clone(), change.path.clone());
        let (icon, tooltip) = if staged {
            (IconName::Minus, "Unstage")
        } else {
            (IconName::Plus, "Stage")
        };
        h_flex()
            .id(SharedString::from(format!("change-{list}-{index}")))
            .debug_selector(move || format!("change-{list}-{index}"))
            .h(px(ROW_HEIGHT))
            .px_3()
            .gap_2()
            .text_sm()
            .cursor_pointer()
            .hover(|row| row.bg(theme.accent))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(GitEvent::OpenDiff {
                    path: opened.clone(),
                    staged,
                });
            }))
            .child(
                div()
                    .id(SharedString::from(format!("kind-{list}-{index}")))
                    .w(px(12.))
                    .flex_none()
                    .text_color(color)
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(kind).build(window, cx)
                    })
                    .child(letter),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(px(180.))
                    .truncate()
                    .child(part(change.path.file_name())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(folder),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .text_xs()
                    .children(
                        change.added.filter(|lines| *lines > 0).map(|lines| {
                            div().text_color(theme.success).child(format!("+{lines}"))
                        }),
                    )
                    .children(
                        change
                            .removed
                            .filter(|lines| *lines > 0)
                            .map(|lines| div().text_color(theme.danger).child(format!("−{lines}"))),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .when(!staged, |buttons| {
                        buttons.child(
                            div()
                                .debug_selector(move || format!("discard-{index}"))
                                .child(button("discard", IconName::Undo2, "Discard").on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.ask_discard(discarded.clone(), window, cx);
                                    }),
                                )),
                        )
                    })
                    .child(
                        div()
                            .debug_selector(move || format!("move-{list}-{index}"))
                            .child(button("move", icon, tooltip).on_click(cx.listener(
                                move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.move_changes(vec![moved.clone()], staged, window, cx);
                                },
                            ))),
                    ),
            )
    }
}

impl Render for GitPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let notice = |text: SharedString| {
            div()
                .p_3()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(text)
        };
        let head = match &self.loaded {
            Loaded::Loading => return notice("Reading the repository…".into()).into_any_element(),
            Loaded::NotRepository => {
                return notice("This folder is not in a Git repository".into())
                    .debug_selector(|| "not-a-repository".into())
                    .into_any_element();
            }
            Loaded::Failed(error) => return notice(error.clone()).into_any_element(),
            Loaded::Status(status) => status.head.clone(),
        };
        let rows = self.rows();
        let count = rows.len();
        let render_rows = cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            rows[range]
                .iter()
                .map(|row| this.render_row(*row, cx))
                .collect::<Vec<_>>()
        });
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_3()
                    .py_1()
                    .gap_2()
                    .text_sm()
                    .child(
                        div()
                            .debug_selector(|| "branch".into())
                            .flex_1()
                            .truncate()
                            .child(head),
                    )
                    .child(
                        Button::new("refresh-git")
                            .ghost()
                            .xsmall()
                            .icon(IconName::RefreshCw)
                            .tooltip("Refresh")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .child(
                uniform_list("changes", count, render_rows)
                    .flex_1()
                    .min_h_0(),
            )
            .child(
                v_flex()
                    .p_2()
                    .gap_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .children(self.error.clone().map(|error| {
                        div()
                            .id("git-error")
                            .debug_selector(|| "git-error".into())
                            .max_h(px(160.))
                            .overflow_y_scroll()
                            .text_xs()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_color(cx.theme().danger)
                            .child(error)
                    }))
                    .child(
                        div()
                            .debug_selector(|| "commit-message".into())
                            .child(Textarea::new(&self.message)),
                    )
                    .child(
                        div().debug_selector(|| "commit".into()).child(
                            Button::new("commit")
                                .primary()
                                .small()
                                .w_full()
                                .label("Commit")
                                .loading(self.working)
                                .disabled(!self.can_commit(cx))
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.commit(window, cx)),
                                ),
                        ),
                    ),
            )
            .into_any_element()
    }
}
