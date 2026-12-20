//! The dialogs that the sidebar and the status bar open.

use chrono::Local;
use domain::state::{LeftTab, Owner, Project};
use gpui::{AppContext as _, Context, PathPromptOptions, Window};

use super::Workspace;
use crate::ui::{
    bot_form::BotForm,
    dialogs::{confirm, open_form},
    reminder_form::ReminderForm,
    settings_form::SettingsForm,
};

impl Workspace {
    pub(super) fn pick_project(&self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add project".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = paths.await;
            // The window is closing if this fails.
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok(Some(paths))) => {
                    for path in paths {
                        this.add_project(path, window, cx);
                    }
                }
                Ok(Err(error)) => {
                    this.notice(format!("Cannot open the folder picker: {error}"), cx);
                }
                Ok(Ok(None)) | Err(_) => {}
            });
        })
        .detach();
    }

    /// Adds a folder, or selects the project that it already is.
    pub fn add_project(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.add_project(&path) {
            self.read_past_sessions(vec![path.clone()], cx);
        }
        self.select_project(path, window, cx);
    }

    pub(super) fn select_project(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.collapsed.remove(&Owner::Project(path.clone()));
        self.selected = Some(path);
        self.show_section(LeftTab::Projects, window, cx);
        self.check_folders();
        self.update_active_project(window, cx);
        self.save(cx);
    }

    pub(super) fn ask_remove_project(
        &self,
        project: &Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = Owner::Project(project.path.clone());
        let title = format!("Remove {}?", project.name());
        let description = "Its folder and its Claude Code history stay on disk.";
        self.ask_remove(owner, title, description, "Remove", window, cx);
    }

    pub(super) fn ask_remove_bot(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let owner = Owner::Bot(id.to_owned());
        let title = format!("Delete {}?", self.owner_name(&owner));
        let description = "This also stops its session. The files in its folder stay.";
        self.ask_remove(owner, title, description, "Delete", window, cx);
    }

    fn ask_remove(
        &self,
        owner: Owner,
        title: String,
        description: &str,
        ok: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        confirm(
            title,
            description.to_owned(),
            ok,
            window,
            cx,
            move |window, cx| {
                this.update(cx, |this, cx| this.remove(&owner, window, cx));
            },
        );
    }

    fn remove(&mut self, owner: &Owner, window: &mut Window, cx: &mut Context<Self>) {
        // Dropping a session stops its adapter.
        self.chats.retain(|chat| chat.owner != *owner);
        match owner {
            Owner::Project(path) => {
                self.state.remove_project(path);
                self.project_panels.remove(path);
                self.selected = self.selected.take().filter(|selected| selected != path);
            }
            Owner::Bot(id) => {
                self.state.remove_bot(id);
                self.selected_bot = self.selected_bot.take().filter(|selected| selected != id);
            }
        }
        self.tab_changed(window, cx);
        self.save(cx);
    }

    /// Creates a bot, or edits the one with `id`.
    pub(super) fn edit_bot(&self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let title = if id.is_some() { "Edit bot" } else { "New bot" };
        let bot = id.as_deref().and_then(|id| self.state.bot(id)).cloned();
        let models = self.models.clone();
        let form = cx.new(|cx| {
            let save = move |draft, _: &mut Window, cx: &mut gpui::App| {
                this.update(cx, |this, cx| {
                    let id = this
                        .state
                        .save_bot(id.as_deref(), draft)
                        .map_err(|e| e.to_string())?;
                    let folder = this.state.bot(&id).map(|bot| bot.folder.clone());
                    this.read_past_sessions(folder.into_iter().collect(), cx);
                    this.check_folders();
                    this.save(cx);
                    Ok(())
                })
            };
            BotForm::new(bot.as_ref(), models, save, window, cx)
        });
        open_form(title, form, window, cx);
    }

    /// Creates a reminder, or edits the one with `id`.
    pub(super) fn edit_reminder(
        &self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let title = if id.is_some() {
            "Edit reminder"
        } else {
            "New reminder"
        };
        let reminder = self
            .state
            .reminders
            .iter()
            .find(|it| Some(&it.id) == id.as_ref())
            .cloned();
        let projects = self
            .state
            .projects
            .iter()
            .map(|project| Owner::Project(project.path.clone()));
        let bots = self.state.bots.iter().map(|bot| Owner::Bot(bot.id.clone()));
        let links = projects
            .chain(bots)
            .map(|owner| (owner.clone(), self.owner_name(&owner)))
            .collect();
        let form = cx.new(|cx| {
            let save = move |draft, window: &mut Window, cx: &mut gpui::App| {
                this.update(cx, |this, cx| {
                    this.state
                        .save_reminder(id.as_deref(), draft, &Local::now())
                        .map_err(|error| error.to_string())?;
                    this.restart_clock(window, cx);
                    this.save(cx);
                    Ok(())
                })
            };
            ReminderForm::new(reminder.as_ref(), links, save, window, cx)
        });
        open_form(title, form, window, cx);
    }

    pub(super) fn ask_delete_reminder(
        &self,
        id: String,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let title = format!("Delete {title}?");
        confirm(
            title,
            "The reminder will not fire again.",
            "Delete",
            window,
            cx,
            move |window, cx| {
                this.update(cx, |this, cx| {
                    this.state.reminders.retain(|reminder| reminder.id != id);
                    this.restart_clock(window, cx);
                    this.save(cx);
                });
            },
        );
    }

    pub(super) fn enable_reminder(
        &mut self,
        id: &str,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(reminder) = self.state.reminders.iter_mut().find(|it| it.id == id) {
            reminder.set_enabled(enabled, &Local::now());
        }
        self.restart_clock(window, cx);
        self.save(cx);
    }

    pub(super) fn edit_settings(&self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let settings = self.state.settings.clone();
        let form = cx.new(|cx| {
            let save = move |settings, _: &mut Window, cx: &mut gpui::App| {
                this.update(cx, |this, cx| {
                    this.state.settings = settings;
                    this.save(cx);
                });
            };
            SettingsForm::new(settings, save, window, cx)
        });
        open_form("Settings", form, window, cx);
    }

    /// Asks before unsaved files are lost, and then closes the window itself.
    pub(super) fn may_close_window(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let unsaved = self.unsaved_files(cx);
        if unsaved == 0 {
            return true;
        }
        let title = match unsaved {
            1 => "Close without saving 1 file?".to_owned(),
            unsaved => format!("Close without saving {unsaved} files?"),
        };
        let description = "Your unsaved changes will be lost.";
        confirm(title, description, "Close", window, cx, |window, _| {
            window.remove_window()
        });
        false
    }
}
