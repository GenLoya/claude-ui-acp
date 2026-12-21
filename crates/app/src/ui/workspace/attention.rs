//! What calls the user: notifications and markers.

use std::time::Duration;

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

    /// Moves the countdowns, and notices folders that went away.
    pub(super) fn start_clock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clock = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let tick = |this: &mut Self, cx: &mut Context<Self>| {
                    this.check_folders();
                    cx.notify();
                };
                if this.update(cx, tick).is_err() {
                    return;
                }
            }
        });
    }
}
