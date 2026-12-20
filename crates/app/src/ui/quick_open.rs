//! Finds a file of the active project by a few letters of its path.

use std::path::PathBuf;

use gpui::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _,
};
use gpui_component::{
    ActiveTheme as _,
    input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp},
    v_flex,
};
use nucleo_matcher::{
    Config, Matcher,
    pattern::{CaseMatching, Normalization, Pattern},
};

use crate::adapters::files::project_files;

const MAX_MATCHES: usize = 12;

pub enum QuickOpenEvent {
    Open(PathBuf),
    Close,
}

pub struct QuickOpen {
    folder: PathBuf,
    query: Entity<InputState>,
    /// `None` while they are being read.
    files: Option<Vec<String>>,
    matches: Vec<String>,
    selected: usize,
    _subscription: Subscription,
}

impl EventEmitter<QuickOpenEvent> for QuickOpen {}

impl QuickOpen {
    pub fn new(folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Find a file"));
        query.update(cx, |query, cx| query.focus(window, cx));
        let subscription = cx.subscribe(&query, |this, _, event, cx| match event {
            InputEvent::Change => this.search(cx),
            InputEvent::Blur => cx.emit(QuickOpenEvent::Close),
            _ => {}
        });
        let files = cx.background_spawn({
            let folder = folder.clone();
            async move { project_files(&folder) }
        });
        cx.spawn(async move |this, cx| {
            let files = files.await;
            // The view is gone when the user closed it.
            let _ = this.update(cx, |this, cx| {
                this.files = Some(files);
                this.search(cx);
            });
        })
        .detach();
        Self {
            folder,
            query,
            files: None,
            matches: Vec::new(),
            selected: 0,
            _subscription: subscription,
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value();
        self.matches = find(self.files.as_deref().unwrap_or_default(), &query);
        self.selected = 0;
        cx.notify();
    }

    fn select(&mut self, down: bool, cx: &mut Context<Self>) {
        let count = self.matches.len().max(1);
        self.selected = (self.selected + if down { 1 } else { count - 1 }) % count;
        cx.notify();
    }

    fn open(&self, index: usize, cx: &mut Context<Self>) {
        if let Some(path) = self.matches.get(index) {
            cx.emit(QuickOpenEvent::Open(self.folder.join(path)));
        }
    }
}

/// The best matches first.
fn find(files: &[String], query: &str) -> Vec<String> {
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    Pattern::parse(query, CaseMatching::Smart, Normalization::Smart)
        .match_list(files, &mut matcher)
        .into_iter()
        .take(MAX_MATCHES)
        .map(|(path, _)| path.clone())
        .collect()
}

impl Render for QuickOpen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let nothing = match &self.files {
            None => Some("Reading the project's files…"),
            Some(_) if self.matches.is_empty() => Some("No file matches"),
            Some(_) => None,
        };
        v_flex()
            .debug_selector(|| "quick-open".into())
            .occlude()
            .w(gpui::px(560.))
            .p_2()
            .gap_1()
            .text_sm()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .shadow_lg()
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.select(false, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.select(true, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &Enter, _, cx| {
                this.open(this.selected, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|_, _: &Escape, _, cx| {
                cx.emit(QuickOpenEvent::Close);
                cx.stop_propagation();
            }))
            .child(Input::new(&self.query))
            .children(nothing.map(|text| {
                div()
                    .px_2()
                    .py_1()
                    .text_color(cx.theme().muted_foreground)
                    .child(text)
            }))
            .children(self.matches.iter().enumerate().map(|(index, path)| {
                div()
                    .id(("match", index))
                    .debug_selector(move || format!("match-{index}"))
                    .px_2()
                    .py_1()
                    .truncate()
                    .cursor_pointer()
                    .when(index == self.selected, |row| row.bg(cx.theme().accent))
                    .child(path.clone())
                    // Before the input loses the focus, which closes the list.
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.open(index, cx);
                            cx.stop_propagation();
                        }),
                    )
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_files_by_scattered_letters() {
        let files =
            ["src/notes.py", "src/main.rs", "README.md", "notes/copy.txt"].map(String::from);
        assert_eq!(find(&files, "notpy")[0], "src/notes.py");
        assert_eq!(find(&files, "main")[..], ["src/main.rs"]);
        assert_eq!(find(&files, "zzz"), Vec::<String>::new());
        assert_eq!(find(&files, "").len(), 4);
    }
}
