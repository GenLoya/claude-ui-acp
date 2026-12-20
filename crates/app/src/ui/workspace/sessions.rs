//! Renaming, forking and deleting the sessions of projects and bots.

use std::time::Duration;

use domain::{
    chat::SessionState,
    state::{self, Layout, Owner},
};
use futures::{FutureExt as _, future::BoxFuture};
use gpui::{AppContext as _, Context, Entity, Window};
use gpui_component::menu::{PopupMenu, PopupMenuItem};

use super::{OpenChat, Workspace};
use crate::{
    adapters::acp::{Failure, PastSession, Start},
    session::{Phase, Session},
    ui::{
        dialogs::{confirm, open_form},
        rename_form::RenameForm,
    },
};

/// An adapter that takes longer to end is killed.
const SHUT_DOWN: Duration = Duration::from_secs(10);

impl Workspace {
    /// Adds what can be done with a stored session to `menu`.
    pub(super) fn session_items(
        &self,
        owner: &Owner,
        id: &str,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu) -> PopupMenu + Clone + use<> {
        let features = self.features;
        let stored = !Layout::is_unstarted(id) && !self.busy.contains(id);
        let works = self.chat(id).is_some_and(|chat| {
            let state = chat.session.read(cx).chat().state();
            matches!(state, SessionState::Working | SessionState::NeedsYou)
        });
        let (this, owner, id) = (cx.weak_entity(), owner.clone(), id.to_owned());
        move |menu| {
            type Action = fn(&mut Workspace, Owner, String, &mut Window, &mut Context<Workspace>);
            let item = |label: &'static str, enabled: bool, action: Action| {
                let (this, owner, id) = (this.clone(), owner.clone(), id.clone());
                PopupMenuItem::new(label)
                    .disabled(!enabled)
                    .on_click(move |_, window, cx| {
                        // The window is closing if this fails.
                        let _ = this.update(cx, |this, cx| {
                            action(this, owner.clone(), id.clone(), window, cx);
                        });
                    })
            };
            let actions: [(bool, &'static str, bool, Action); 3] = [
                (features.rename, "Rename chat…", true, Self::ask_rename),
                (features.fork, "Fork chat", !works, Self::fork),
                (features.delete, "Delete chat…", true, Self::ask_delete),
            ];
            actions.into_iter().filter(|(offered, ..)| *offered).fold(
                menu,
                |menu, (_, label, enabled, action)| {
                    menu.item(item(label, stored && enabled, action))
                },
            )
        }
    }

    /// Keeps a session in the list of past ones, as it is now.
    pub(super) fn remember(&mut self, session: &Entity<Session>, cx: &Context<Self>) {
        let Some(chat) = self.chats.iter().find(|chat| chat.session == *session) else {
            return;
        };
        if Layout::is_unstarted(&chat.id) {
            return;
        }
        let session = session.read(cx);
        let past = self.past.entry(session.cwd().to_owned()).or_default();
        let index = past.iter().position(|past| past.id == chat.id);
        let index = index.unwrap_or_else(|| {
            past.push(PastSession {
                id: chat.id.clone(),
                title: None,
                updated_at: None,
            });
            past.len() - 1
        });
        let past = &mut past[index];
        if let Some(title) = session.title() {
            past.title = Some(title.to_owned());
        } else if past.title.is_none() {
            past.title = session.first_message().map(Into::into);
        }
        past.updated_at = session.last_activity().or(past.updated_at);
    }

    fn set_past_title(&mut self, id: &str, title: String) {
        let past = self.past.values_mut().flatten();
        for session in past.filter(|session| session.id == id) {
            session.title = Some(title.clone());
        }
    }

    fn ask_rename(
        &mut self,
        owner: Owner,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self.session_title(&owner, &id, cx);
        let this = cx.entity();
        let form = cx.new(|cx| {
            let save = move |title, window: &mut Window, cx: &mut gpui::App| {
                this.update(cx, |this, cx| this.rename(id.clone(), title, window, cx));
            };
            RenameForm::new(title, save, window, cx)
        });
        open_form("Rename chat", form, window, cx);
    }

    fn rename(&mut self, id: String, title: String, window: &Window, cx: &mut Context<Self>) {
        // An open session answers with its new title.
        if let Some(chat) = self.chat(&id)
            && *chat.session.read(cx).phase() == Phase::Open
        {
            return chat.session.read(cx).rename(title);
        }
        let claude = self.services.claude.clone();
        let renamed = claude.rename(self.adapter_path(), id.clone(), title.clone());
        self.manage(
            id.clone(),
            renamed,
            "The chat was not renamed",
            move |this, _, _| this.set_past_title(&id, title),
            window,
            cx,
        );
    }

    fn fork(&mut self, owner: Owner, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder(&owner) else {
            return;
        };
        let start = Start::Fork {
            session_id: id,
            role: self.role(&owner),
        };
        let claude = self.services.claude.clone();
        let session = claude.open(self.adapter_path(), folder, start, cx);
        self.add_session(owner, session.clone(), window, cx);
        if let Some(chat) = self.chats.iter_mut().find(|chat| chat.session == session) {
            chat.forked = true;
        }
    }

    fn ask_delete(
        &mut self,
        owner: Owner,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = format!("Delete “{}”?", self.session_title(&owner, &id, cx));
        let description = "Claude Code deletes its history for good, also for the terminal. \
                           Close it there first if it is open.";
        let this = cx.entity();
        confirm(
            title,
            description,
            "Delete",
            window,
            cx,
            move |window, cx| {
                this.update(cx, |this, cx| this.delete(id.clone(), window, cx));
            },
        );
    }

    /// Stops the session, and then deletes its history.
    fn delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.chats.iter().position(|chat| chat.id == id);
        let ended = index.map(|index| {
            // The row stays until the history is gone.
            let session = self.chats[index].session.clone();
            self.remember(&session, cx);
            let OpenChat { session, .. } = self.chats.remove(index);
            session.update(cx, |session, _| session.shut_down())
        });
        self.close_chat(&id, window, cx);

        let timer = cx.background_executor().timer(SHUT_DOWN);
        let claude = self.services.claude.clone();
        let deleted = claude.delete(self.adapter_path(), id.clone());
        let deleted = async move {
            // Otherwise the adapter could write the history again.
            if let Some(ended) = ended {
                futures::future::select(ended, timer).await;
            }
            deleted.await
        };
        let forgotten = id.clone();
        let forget = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            for past in this.past.values_mut() {
                past.retain(|session| session.id != forgotten);
            }
            for bot in &mut this.state.bots {
                bot.forget_session(&forgotten);
            }
            this.save(cx);
        };
        let problem = "The chat was not deleted";
        self.manage(id, deleted.boxed(), problem, forget, window, cx);
    }

    fn close_chat(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = |tab: &state::Tab| matches!(tab, state::Tab::Chat { session_id, .. } if session_id == id);
        if let Some(index) = self.state.layout.tabs.iter().position(is_open) {
            self.state.layout.close_tab(index);
            self.tab_changed(window, cx);
            self.save(cx);
        }
    }

    /// Shows the session as busy until `work` is done, and then runs `done` or
    /// says why it failed.
    fn manage(
        &mut self,
        id: String,
        work: BoxFuture<'static, Result<(), Failure>>,
        problem: &'static str,
        done: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.busy.insert(id.clone());
        cx.notify();
        let work = cx.background_spawn(work);
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            // The window is closing if this fails.
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy.remove(&id);
                match result {
                    Ok(()) => done(this, window, cx),
                    Err(failure) => this.notice(format!("{problem}: {}", failure.message), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
