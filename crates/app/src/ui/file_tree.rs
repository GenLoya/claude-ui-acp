//! The Files tab of the right panel: one folder as a tree.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use gpui::{
    AppContext as _, Context, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollStrategy, SharedString, StatefulInteractiveElement as _,
    Styled as _, UniformListScrollHandle, Window, div, prelude::FluentBuilder as _, px,
    uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{ContextMenuExt as _, PopupMenuItem},
    v_flex,
};

use crate::adapters::files::{Entry, list_folder};

const ROW_HEIGHT: f32 = 24.;
const INDENT: f32 = 14.;

pub enum TreeEvent {
    OpenFile(PathBuf),
    /// Show the active file tab in the tree.
    RevealActive,
}

pub struct FileTree {
    root: PathBuf,
    /// The expanded folders. An empty list can also be one still being read.
    folders: HashMap<PathBuf, Vec<Entry>>,
    show_ignored: bool,
    selected: Option<PathBuf>,
    /// Scroll to the selected entry when its folder has been read.
    reveal: bool,
    error: Option<SharedString>,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<TreeEvent> for FileTree {}

impl FileTree {
    pub fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            root: root.clone(),
            folders: HashMap::new(),
            show_ignored: false,
            selected: None,
            reveal: false,
            error: None,
            scroll: UniformListScrollHandle::new(),
        };
        this.expand(root, cx);
        this
    }

    fn expand(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.folders.entry(folder.clone()).or_default();
        self.read(folder, cx);
    }

    fn read(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let show_ignored = self.show_ignored;
        let list = cx.background_spawn({
            let folder = folder.clone();
            async move { list_folder(&folder, show_ignored) }
        });
        cx.spawn(async move |this, cx| {
            let list = list.await;
            // The tree is gone when its project was removed.
            let _ = this.update(cx, |this, cx| {
                // It was closed, or listed in the other way, meanwhile.
                if this.show_ignored != show_ignored || !this.folders.contains_key(&folder) {
                    return;
                }
                match list {
                    Ok(entries) => {
                        this.error = None;
                        this.folders.insert(folder, entries);
                    }
                    Err(error) if folder == this.root => {
                        this.error = Some(error.to_string().into())
                    }
                    // Its parent's own change takes it away.
                    Err(_) => this.close(&folder),
                }
                this.scroll_to_revealed();
                cx.notify();
            });
        })
        .detach();
    }

    fn close(&mut self, folder: &Path) {
        self.folders.retain(|open, _| !open.starts_with(folder));
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        for folder in self.folders.keys().cloned().collect::<Vec<_>>() {
            self.read(folder, cx);
        }
    }

    /// Reads the expanded folders that hold any of the changed `paths` again.
    pub fn changed(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        // It decides what other folders show.
        if paths
            .iter()
            .any(|path| path.file_name().is_some_and(|name| name == ".gitignore"))
        {
            return self.refresh(cx);
        }
        let touched = |folder: &&PathBuf| {
            paths
                .iter()
                .any(|path| path.parent() == Some(folder) || path == *folder)
        };
        for folder in self
            .folders
            .keys()
            .filter(touched)
            .cloned()
            .collect::<Vec<_>>()
        {
            self.read(folder, cx);
        }
    }

    /// Expands the tree down to `path` and selects it.
    pub fn reveal(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !path.starts_with(&self.root) {
            return;
        }
        self.selected = Some(path.to_owned());
        self.reveal = true;
        let inside = |folder: &&Path| folder.starts_with(&self.root);
        let folders = path
            .ancestors()
            .skip(1)
            .take_while(inside)
            .map(Path::to_owned);
        for folder in folders.collect::<Vec<_>>() {
            self.expand(folder, cx);
        }
        cx.notify();
    }

    fn scroll_to_revealed(&mut self) {
        let Some(selected) = self.selected.clone().filter(|_| self.reveal) else {
            return;
        };
        if let Some(row) = self
            .rows()
            .iter()
            .position(|(_, entry)| entry.path == selected)
        {
            self.reveal = false;
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    fn click(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        self.selected = Some(entry.path.clone());
        self.reveal = false;
        if !entry.is_folder {
            cx.emit(TreeEvent::OpenFile(entry.path.clone()));
        } else if self.folders.contains_key(&entry.path) {
            self.close(&entry.path);
        } else {
            self.expand(entry.path.clone(), cx);
        }
        cx.notify();
    }

    /// The visible entries, with their depth.
    fn rows(&self) -> Vec<(usize, Entry)> {
        let mut rows = Vec::new();
        self.add_rows(&self.root, 0, &mut rows);
        rows
    }

    fn add_rows(&self, folder: &Path, depth: usize, rows: &mut Vec<(usize, Entry)>) {
        for entry in self.folders.get(folder).into_iter().flatten() {
            rows.push((depth, entry.clone()));
            if entry.is_folder {
                self.add_rows(&entry.path, depth + 1, rows);
            }
        }
    }

    fn render_row(
        &self,
        index: usize,
        depth: usize,
        entry: &Entry,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let open = self.folders.contains_key(&entry.path);
        let icon = match (entry.is_folder, open) {
            (true, true) => IconName::FolderOpen,
            (true, false) => IconName::FolderClosed,
            (false, _) => IconName::File,
        };
        let name = entry.name();
        let selector = format!("tree-{name}");
        let (clicked, path) = (entry.clone(), entry.path.clone());
        h_flex()
            .id(("tree", index))
            .debug_selector(move || selector)
            .h(px(ROW_HEIGHT))
            .pl(px(12. + INDENT * depth as f32))
            .pr_2()
            .gap_2()
            .text_sm()
            .cursor_pointer()
            .when(entry.ignored, |row| {
                row.text_color(cx.theme().muted_foreground).opacity(0.6)
            })
            .when(self.selected.as_ref() == Some(&entry.path), |row| {
                row.bg(cx.theme().accent)
            })
            .hover(|row| row.bg(cx.theme().accent))
            .on_click(cx.listener(move |this, _, _, cx| this.click(&clicked, cx)))
            .child(
                Icon::new(icon)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(div().min_w_0().truncate().child(name))
            .context_menu(move |menu, _, _| {
                let path = path.clone();
                menu.item(
                    PopupMenuItem::new("Show in file manager")
                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                )
            })
    }
}

impl Render for FileTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows();
        let count = rows.len();
        let render_rows = cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            let visible = range.clone().zip(&rows[range]);
            visible
                .map(|(index, (depth, entry))| {
                    this.render_row(index, *depth, entry, cx).into_any_element()
                })
                .collect::<Vec<_>>()
        });
        let button = |id: &'static str, icon, tooltip: &'static str| {
            Button::new(id).ghost().xsmall().icon(icon).tooltip(tooltip)
        };
        let root = self.root.file_name().unwrap_or(self.root.as_os_str());
        v_flex()
            .debug_selector(|| "file-tree".into())
            .size_full()
            .child(
                h_flex()
                    .px_3()
                    .py_1()
                    .text_sm()
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .child(root.to_string_lossy().into_owned()),
                    )
                    .child(
                        div().debug_selector(|| "reveal-active".into()).child(
                            button("reveal-active", IconName::Frame, "Reveal in tree").on_click(
                                cx.listener(|_, _, _, cx| cx.emit(TreeEvent::RevealActive)),
                            ),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "show-ignored".into()).child(
                            button("show-ignored", IconName::Eye, "Show ignored files")
                                .selected(self.show_ignored)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_ignored = !this.show_ignored;
                                    this.refresh(cx);
                                    cx.notify();
                                })),
                        ),
                    )
                    .child(
                        button("refresh-tree", IconName::RefreshCw, "Refresh")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .children(self.error.clone().map(|error| {
                div()
                    .p_3()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error)
            }))
            .child(
                uniform_list("files", count, render_rows)
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .min_h_0(),
            )
    }
}
