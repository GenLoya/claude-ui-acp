//! What calls the user: notifications, markers and reminders.

use std::time::Duration;

use chrono::{DateTime, Local, TimeZone, Utc};
use domain::{
    attention::Happening,
    chat::SessionState,
    state::{self, Owner},
};
use futures::{StreamExt as _, channel::mpsc::UnboundedReceiver};
use gpui::{App, Context, Entity, Window};

use super::Workspace;
use crate::{
    adapters::notifier::{Target, Toast},
    session::Session,
};

/// The reset countdowns show minutes.
const TICK: Duration = Duration::from_secs(60);

impl Workspace {
    /// Opens what the user clicks on in notifications.
    pub fn follow_clicks(
        &mut self,
        mut clicks: UnboundedReceiver<Option<Target>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(target) = clicks.next().await {
                let open = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    cx.activate(true);
                    window.activate_window();
                    if let Some(target) = target {
                        this.open_target(target, window, cx);
                    }
                };
                if this.update_in(cx, open).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn open_target(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            Target::Session(id) => {
                if let Some(chat) = self.chat(&id) {
                    self.open_chat(chat.owner.clone(), id, window, cx);
                }
            }
            Target::Owner(Owner::Bot(id)) if self.state.bot(&id).is_some() => {
                self.open_bot(&id, window, cx);
            }
            Target::Owner(Owner::Project(path)) => {
                let owner = Owner::Project(path.clone());
                let latest = self
                    .session_rows(&owner, cx)
                    .first()
                    .map(|row| row.id.clone());
                self.select_project(path, window, cx);
                if let Some(id) = latest {
                    self.open_chat(owner, id, window, cx);
                }
            }
            Target::Owner(Owner::Bot(_)) => {}
        }
    }

    /// Whether the user is looking at the chat `id`.
    fn is_watched(&self, id: &str, window: &Window) -> bool {
        let active = matches!(
            self.active_tab(),
            Some(state::Tab::Chat { session_id, .. }) if session_id == id
        );
        active && window.is_window_active()
    }

    pub(super) fn state_changed(
        &mut self,
        session: &Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.chats.iter().position(|chat| chat.session == *session) else {
            return;
        };
        let state = session.read(cx).chat().state();
        let watched = self.is_watched(&self.chats[index].id, window);
        self.chats[index].unseen.state_changed(state, watched);

        let chat = &self.chats[index];
        let Some(happening) = Happening::of(state) else {
            return;
        };
        if !happening.notifies(&self.state.settings, self.is_muted(&chat.owner), watched) {
            return;
        }
        let what = match happening {
            Happening::NeedsYou => "needs your input",
            Happening::Done => "is done",
            Happening::Failed => "failed",
        };
        self.services.notifier.show(Toast {
            title: self.owner_name(&chat.owner).to_string(),
            body: format!("{} {what}", self.session_title(&chat.owner, &chat.id, cx)),
            target: Some(Target::Session(chat.id.clone())),
        });
    }

    fn is_muted(&self, owner: &Owner) -> bool {
        match owner {
            Owner::Project(path) => self
                .state
                .projects
                .iter()
                .any(|project| project.path == *path && project.muted),
            Owner::Bot(id) => self.state.bot(id).is_some_and(|bot| bot.muted),
        }
    }

    pub(super) fn toggle_muted(&mut self, owner: &Owner, cx: &mut Context<Self>) {
        let muted = match owner {
            Owner::Project(path) => self
                .state
                .projects
                .iter_mut()
                .find(|project| project.path == *path)
                .map(|project| &mut project.muted),
            Owner::Bot(id) => self.state.bot_mut(id).map(|bot| &mut bot.muted),
        };
        if let Some(muted) = muted {
            *muted = !*muted;
        }
        self.save(cx);
    }

    pub(super) fn mark_active_seen(&mut self, cx: &mut Context<Self>) {
        let Some(state::Tab::Chat { session_id, .. }) = self.active_tab().cloned() else {
            return;
        };
        if let Some(chat) = self.chats.iter_mut().find(|chat| chat.id == session_id) {
            chat.unseen.opened();
            cx.notify();
        }
    }

    /// How many sessions are in `state`.
    pub(super) fn count(&self, state: SessionState, cx: &App) -> usize {
        self.chats
            .iter()
            .filter(|chat| chat.session.read(cx).chat().state() == state)
            .count()
    }

    /// Raises the reminders that were missed, then each one when it is due.
    pub(super) fn start_clock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fire_reminders(&Local::now(), true, cx);
        self.restart_clock(window, cx);
    }

    /// After a change of the reminders, the clock may have to ring earlier.
    pub(super) fn restart_clock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clock = cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(wait) = this.update(cx, |this, _| this.next_tick(Utc::now())) else {
                    return;
                };
                cx.background_executor().timer(wait).await;
                let tick = |this: &mut Self, cx: &mut Context<Self>| {
                    this.fire_reminders(&Local::now(), false, cx);
                    this.check_folders();
                    cx.notify();
                };
                if this.update(cx, tick).is_err() {
                    return;
                }
            }
        });
    }

    /// A computer that wakes up from sleep is at most one tick late.
    fn next_tick(&self, now: DateTime<Utc>) -> Duration {
        let due = self
            .state
            .next_reminder()
            .map(|due| (due - now).to_std().unwrap_or_default());
        due.map_or(TICK, |due| due.min(TICK))
    }

    pub(super) fn fire_reminders<Tz: TimeZone>(
        &mut self,
        now: &DateTime<Tz>,
        launch: bool,
        cx: &mut Context<Self>,
    ) {
        let fired = self.state.fire_reminders(now, launch);
        if fired.is_empty() {
            return;
        }
        for reminder in fired {
            let missed = if reminder.missed { " (missed)" } else { "" };
            self.services.notifier.show(Toast {
                title: format!("{}{missed}", reminder.title),
                body: reminder.message.unwrap_or_default(),
                target: reminder.link.map(Target::Owner),
            });
        }
        self.save(cx);
    }
}
