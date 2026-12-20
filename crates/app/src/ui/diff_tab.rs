//! A read-only diff of one file in a center tab.

use std::path::PathBuf;

use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Window, div,
};
use gpui_component::{
    ActiveTheme as _,
    diff::{Diff, DiffFile, DiffState},
};

use crate::adapters::git;

pub struct DiffTab {
    folder: PathBuf,
    path: PathBuf,
    staged: bool,
    patch: Option<String>,
    shown: Shown,
    reading: bool,
    read_again: bool,
}

enum Shown {
    Text(SharedString),
    Diff(Entity<DiffState>),
}

impl DiffTab {
    /// `path` starts from the repository that `folder` is in.
    pub fn new(folder: PathBuf, path: PathBuf, staged: bool, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            folder,
            path,
            staged,
            patch: None,
            shown: Shown::Text("Reading the changes…".into()),
            reading: false,
            read_again: false,
        };
        this.refresh(cx);
        this
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.reading {
            self.read_again = true;
            return;
        }
        self.reading = true;
        let (folder, path, staged) = (self.folder.clone(), self.path.clone(), self.staged);
        let patch = cx.background_spawn(async move { git::diff(&folder, &path, staged) });
        cx.spawn(async move |this, cx| {
            let patch = patch.await;
            // The view is gone when its tab was closed.
            let _ = this.update(cx, |this, cx| {
                this.reading = false;
                this.show(patch, cx);
                if std::mem::take(&mut this.read_again) {
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn show(&mut self, patch: Result<String, String>, cx: &mut Context<Self>) {
        let patch = match patch {
            // The same diff keeps its scroll position.
            Ok(patch) if self.patch.as_ref() == Some(&patch) => return,
            Ok(patch) => patch,
            Err(error) => {
                self.patch = None;
                self.shown = Shown::Text(error.into());
                cx.notify();
                return;
            }
        };
        self.shown = match DiffFile::parse(&patch) {
            _ if patch.is_empty() => Shown::Text("This file has no changes any more".into()),
            Ok(files)
                if files
                    .iter()
                    .any(|file| file.additions() + file.deletions() > 0) =>
            {
                match &self.shown {
                    Shown::Diff(state) => {
                        state.update(cx, |state, cx| state.set_files(files, cx));
                        Shown::Diff(state.clone())
                    }
                    Shown::Text(_) => Shown::Diff(cx.new(|cx| DiffState::new(files, cx))),
                }
            }
            // A binary file, a rename or a change of mode.
            Ok(_) | Err(_) => Shown::Text(patch.clone().into()),
        };
        self.patch = Some(patch);
        cx.notify();
    }
}

impl Render for DiffTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.shown {
            Shown::Text(text) => div()
                .p_4()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(text.clone())
                .into_any_element(),
            Shown::Diff(state) => div()
                .debug_selector(|| "diff".into())
                .size_full()
                .child(Diff::new(state))
                .into_any_element(),
        }
    }
}
