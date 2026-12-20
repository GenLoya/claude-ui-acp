//! The right panel, which follows the active project.

use std::path::{Path, PathBuf};

use domain::state::{self, RightTab};
use futures::StreamExt as _;
use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Subscription, Task, Window, div, prelude::FluentBuilder as _,
};
use gpui_component::{
    ActiveTheme as _,
    tab::{Tab, TabBar},
    v_flex,
};
use ignore::gitignore::Gitignore;

use super::Workspace;
use crate::{
    adapters::watch::watch,
    ui::{
        agents_panel::{AgentsEvent, AgentsPanel},
        file_tree::{FileTree, TreeEvent},
        git_panel::{GitEvent, GitPanel},
    },
};

pub(super) struct ProjectPanels {
    pub(super) git: Entity<GitPanel>,
    pub(super) files: Entity<FileTree>,
    _subscriptions: [Subscription; 2],
}

/// Follows the changes on disk in the active project.
pub(super) struct ProjectWatch {
    folder: PathBuf,
    _task: Task<()>,
}

impl Workspace {
    /// The folder that the right panel shows: that of the focused tab.
    pub(super) fn active_folder(&self) -> Option<PathBuf> {
        match self.active_tab() {
            Some(state::Tab::Chat { owner, .. }) => self.folder(owner),
            Some(state::Tab::File { project, .. } | state::Tab::Diff { project, .. }) => {
                Some(project.clone())
            }
            None => self.selected.clone(),
        }
    }

    pub(super) fn update_active_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.active_folder();
        self.agents
            .update(cx, |agents, cx| agents.set_project(folder.as_deref(), cx));
        if self.watch.as_ref().map(|watch| &watch.folder) == folder.as_ref() {
            return;
        }
        self.watch = folder
            .as_ref()
            .map(|folder| watch_project(folder.clone(), cx));
        let Some(folder) = folder else { return };
        if let Some(panels) = self.project_panels.get(&folder) {
            // Nothing watched them while another project was active.
            panels.git.update(cx, |git, cx| git.refresh(cx));
            panels.files.update(cx, |files, cx| files.refresh(cx));
            return;
        }
        let git = cx.new(|cx| GitPanel::new(folder.clone(), window, cx));
        let files = cx.new(|cx| FileTree::new(folder.clone(), cx));
        let (git_folder, tree_folder) = (folder.clone(), folder.clone());
        let subscriptions = [
            cx.subscribe_in(&git, window, move |this, _, event, window, cx| {
                let GitEvent::OpenDiff { path, staged } = event;
                let project = git_folder.clone();
                let tab = state::Tab::Diff {
                    project,
                    path: path.clone(),
                    staged: *staged,
                };
                this.open_tab(tab, window, cx);
            }),
            cx.subscribe_in(
                &files,
                window,
                move |this, _, event, window, cx| match event {
                    TreeEvent::OpenFile(path) => {
                        this.open_file(tree_folder.clone(), path.clone(), window, cx);
                    }
                    TreeEvent::RevealActive => this.reveal_active_file(cx),
                },
            ),
        ];
        self.project_panels.insert(
            folder,
            ProjectPanels {
                git,
                files,
                _subscriptions: subscriptions,
            },
        );
    }

    pub(super) fn follow_agents(
        agents: &Entity<AgentsPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(agents, window, |this, _, event, window, cx| {
            let AgentsEvent::OpenFile(path) = event;
            // The user's own definitions are in no project.
            let project = this
                .active_folder()
                .or_else(|| path.parent().map(Path::to_owned))
                .unwrap_or_default();
            this.open_file(project, path.clone(), window, cx);
        })
    }

    pub(super) fn reveal_active_file(&mut self, cx: &mut Context<Self>) {
        let Some(state::Tab::File { project, path }) = self.active_tab().cloned() else {
            return self.notice("Focus a file tab to reveal its file", cx);
        };
        let Some(panels) = self.project_panels.get(&project) else {
            return;
        };
        panels.files.update(cx, |files, cx| files.reveal(&path, cx));
        self.state.layout.right_tab = RightTab::Files;
        self.state.layout.right_visible = true;
        self.save(cx);
    }

    fn project_changed(
        &mut self,
        folder: &Path,
        paths: &[PathBuf],
        git: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(panels) = self.project_panels.get(folder) else {
            return;
        };
        panels
            .files
            .update(cx, |files, cx| files.changed(paths, cx));
        if git {
            panels.git.update(cx, |git, cx| git.refresh_soon(cx));
            for ((project, ..), diff) in &self.diffs {
                if project == folder {
                    diff.update(cx, |diff, cx| diff.refresh(cx));
                }
            }
        }
    }

    pub(super) fn render_right_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        const TABS: [(RightTab, &str); 3] = [
            (RightTab::Git, "Git"),
            (RightTab::Files, "Files"),
            (RightTab::Agents, "Agents"),
        ];
        let right_tab = self.state.layout.right_tab;
        let selected = TABS.iter().position(|(tab, _)| *tab == right_tab);
        let panels = self
            .active_folder()
            .and_then(|folder| self.project_panels.get(&folder));
        let content = match (right_tab, panels) {
            (RightTab::Agents, _) => Some(self.agents.clone().into_any_element()),
            (RightTab::Git, Some(panels)) => Some(panels.git.clone().into_any_element()),
            (RightTab::Files, Some(panels)) => Some(panels.files.clone().into_any_element()),
            (RightTab::Git | RightTab::Files, None) => None,
        };
        v_flex()
            .debug_selector(|| "right-panel".into())
            .size_full()
            .child(
                TabBar::new("right-tabs")
                    .w_full()
                    .children(TABS.map(|(_, label)| {
                        Tab::new()
                            .label(label)
                            .debug_selector(move || format!("right-{label}"))
                    }))
                    .when_some(selected, |bar, index| bar.selected_index(index))
                    .on_click(cx.listener(|this, index: &usize, _, cx| {
                        this.state.layout.right_tab = TABS[*index].0;
                        this.save(cx);
                    })),
            )
            .child(div().flex_1().min_h_0().children(content.or_else(|| {
                let text = div()
                    .p_3()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("No active project");
                Some(text.into_any_element())
            })))
    }
}

/// Whether the Git panel can show something else after `path` changed.
fn concerns_git(path: &Path, folder: &Path, ignored: &Gitignore) -> bool {
    let Ok(relative) = path.strip_prefix(folder) else {
        return true;
    };
    match relative.strip_prefix(".git") {
        // Objects and locks change much more often than what they lead to.
        Ok(inside) => {
            inside == Path::new("index")
                || inside == Path::new("HEAD")
                || inside.starts_with("refs")
        }
        Err(_) => !ignored
            .matched_path_or_any_parents(relative, false)
            .is_ignore(),
    }
}

fn watch_project(folder: PathBuf, cx: &mut Context<Workspace>) -> ProjectWatch {
    let watched = folder.clone();
    let task = cx.spawn(async move |this, cx| {
        let started = cx
            .background_spawn({
                let folder = watched.clone();
                // Large folders take a while.
                async move {
                    let (ignored, _) = Gitignore::new(folder.join(".gitignore"));
                    watch(&folder, true).map(|started| (started, ignored))
                }
            })
            .await;
        let ((_watch, mut changes), ignored) = match started {
            Ok(started) => started,
            Err(error) => {
                let message = format!("Changes in {} do not show: {error}", watched.display());
                // The window is closing if this fails.
                let _ = this.update(cx, |this, cx| this.notice(message, cx));
                return;
            }
        };
        while let Some(mut paths) = changes.next().await {
            while let Ok(more) = changes.try_recv() {
                paths.extend(more);
            }
            let git = paths
                .iter()
                .any(|path| concerns_git(path, &watched, &ignored));
            let changed = |this: &mut Workspace, cx: &mut Context<Workspace>| {
                this.project_changed(&watched, &paths, git, cx);
            };
            if this.update(cx, changed).is_err() {
                return;
            }
        }
    });
    ProjectWatch {
        folder,
        _task: task,
    }
}

#[cfg(test)]
mod tests {
    use ignore::gitignore::GitignoreBuilder;

    use super::*;

    #[test]
    fn only_some_changes_concern_git() {
        let mut builder = GitignoreBuilder::new("/p");
        builder.add_line(None, "target/").unwrap();
        builder.add_line(None, "*.log").unwrap();
        let ignored = builder.build().unwrap();
        let concerns = |path: &str| concerns_git(Path::new(path), Path::new("/p"), &ignored);
        for path in [
            "/p/src/a.rs",
            "/p/.git/index",
            "/p/.git/HEAD",
            "/p/.git/refs/heads/main",
        ] {
            assert!(concerns(path), "{path}");
        }
        for path in [
            "/p/target/debug/a",
            "/p/a.log",
            "/p/.git/index.lock",
            "/p/.git/objects/ab/c",
        ] {
            assert!(!concerns(path), "{path}");
        }
    }
}
