//! The Agents tab of the right panel: the subagents that Claude can launch.

use std::{
    fs,
    path::{Path, PathBuf},
};

use domain::subagent::Definition;
use futures::StreamExt as _;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Task,
    Window, div, prelude::FluentBuilder as _,
};
use gpui_component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState, Textarea, TextareaState},
    v_flex,
};

use super::dialogs::{Form, confirm, error_line, field, open_form};
use crate::adapters::{
    agents::{self, AgentFile},
    watch::watch,
};

pub enum AgentsEvent {
    OpenFile(PathBuf),
}

struct Scope {
    title: &'static str,
    folder: PathBuf,
    files: Vec<AgentFile>,
    error: Option<SharedString>,
    _watch: Task<()>,
}

pub struct AgentsPanel {
    user: Option<Scope>,
    project: Option<Scope>,
}

impl EventEmitter<AgentsEvent> for AgentsPanel {}

/// Where Claude Code looks for definitions, in the home folder or a project.
fn agents_folder(root: &Path) -> PathBuf {
    root.join(".claude").join("agents")
}

impl AgentsPanel {
    pub fn new(home: Option<&Path>, cx: &mut Context<Self>) -> Self {
        Self {
            user: home.map(|home| scope("User", home, cx)),
            project: None,
        }
    }

    pub fn set_project(&mut self, project: Option<&Path>, cx: &mut Context<Self>) {
        let folder = project.map(agents_folder);
        let is_user =
            folder.is_some() && self.user.as_ref().map(|user| &user.folder) == folder.as_ref();
        if self.project.as_ref().map(|shown| &shown.folder) != folder.as_ref() {
            self.project = project
                .filter(|_| !is_user)
                .map(|project| scope("Project", project, cx));
            cx.notify();
        }
    }

    fn loaded(
        &mut self,
        folder: &Path,
        files: std::io::Result<Vec<AgentFile>>,
        cx: &mut Context<Self>,
    ) {
        let scopes = [&mut self.user, &mut self.project].into_iter().flatten();
        for scope in scopes.filter(|scope| scope.folder == folder) {
            match &files {
                Ok(files) => {
                    scope.files.clone_from(files);
                    scope.error = None;
                }
                Err(error) => scope.error = Some(error.to_string().into()),
            }
        }
        cx.notify();
    }

    fn edit(
        &self,
        folder: PathBuf,
        file: Option<(PathBuf, Definition)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = if file.is_some() {
            "Edit subagent"
        } else {
            "New subagent"
        };
        let form = cx.new(|cx| AgentForm::new(folder, file, window, cx));
        open_form(title, form, window, cx);
    }

    fn ask_delete(&self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let title = format!("Delete {}?", path.file_name().unwrap_or_default().display());
        let this = cx.entity();
        confirm(
            title,
            "This deletes the file.",
            "Delete",
            window,
            cx,
            move |_, cx| {
                // On success, the watcher updates the list.
                if let Err(error) = fs::remove_file(&path) {
                    this.update(cx, |this, cx| {
                        let scopes = [&mut this.user, &mut this.project].into_iter().flatten();
                        for scope in scopes.filter(|scope| path.starts_with(&scope.folder)) {
                            scope.error = Some(format!("Cannot delete the file: {error}").into());
                        }
                        cx.notify();
                    });
                }
            },
        );
    }

    fn render_scope(&self, scope: &Scope, cx: &Context<Self>) -> impl IntoElement {
        let folder = scope.folder.clone();
        let title = scope.title;
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .text_xs()
                    .text_color(muted)
                    .child(div().flex_1().child(title))
                    .child(
                        div()
                            .debug_selector(move || format!("new-agent-{title}"))
                            .child(
                                Button::new(SharedString::from(format!("new-agent-{title}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Plus)
                                    .tooltip("New subagent")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.edit(folder.clone(), None, window, cx);
                                    })),
                            ),
                    ),
            )
            .child(error_line(scope.error.as_ref(), cx))
            .when(scope.files.is_empty() && scope.error.is_none(), |list| {
                list.child(div().text_sm().text_color(muted).child("No subagents"))
            })
            .children(
                scope
                    .files
                    .iter()
                    .map(|file| self.render_file(scope, file, cx)),
            )
    }

    fn render_file(&self, scope: &Scope, file: &AgentFile, cx: &Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let file_name = file
            .path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let id = |part: &str| SharedString::from(format!("{part}-{}-{file_name}", scope.title));
        let (name, text, model) = match &file.definition {
            Ok(definition) => (
                definition.name.clone(),
                definition.description.clone(),
                definition.model.clone(),
            ),
            Err(reason) => (file_name.clone(), reason.clone(), None),
        };
        let definition = file.definition.as_ref().ok().cloned();
        let (folder, broken) = (scope.folder.clone(), definition.is_none());
        let (clicked, opened, deleted) = (file.path.clone(), file.path.clone(), file.path.clone());
        let selector = id("agent").to_string();
        let delete_selector = format!("delete-{selector}");
        v_flex()
            .id(id("agent"))
            .debug_selector(move || selector)
            .px_2()
            .py_1()
            .rounded(cx.theme().radius)
            .cursor_pointer()
            .hover(|row| row.bg(cx.theme().accent))
            .on_click(cx.listener(move |this, _, window, cx| match &definition {
                Some(definition) => {
                    let file = Some((clicked.clone(), definition.clone()));
                    this.edit(folder.clone(), file, window, cx);
                }
                None => cx.emit(AgentsEvent::OpenFile(clicked.clone())),
            }))
            .child(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .when(broken, |row| {
                        row.child(
                            Icon::new(IconName::TriangleAlert)
                                .xsmall()
                                .text_color(cx.theme().danger),
                        )
                    })
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .children(model.map(|model| div().text_xs().text_color(muted).child(model)))
                    .child(
                        Button::new(id("open"))
                            .ghost()
                            .xsmall()
                            .icon(IconName::FileText)
                            .tooltip("Open the file")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                cx.emit(AgentsEvent::OpenFile(opened.clone()));
                            })),
                    )
                    .child(
                        div().debug_selector(move || delete_selector).child(
                            Button::new(id("delete"))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .tooltip("Delete")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.ask_delete(deleted.clone(), window, cx);
                                })),
                        ),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .line_clamp(2)
                    .text_color(if broken { cx.theme().danger } else { muted })
                    .child(text),
            )
    }
}

/// Lists the definitions under `root`, again after each change on disk.
fn scope(title: &'static str, root: &Path, cx: &mut Context<AgentsPanel>) -> Scope {
    let folder = agents_folder(root);
    let (listed, root) = (folder.clone(), root.to_owned());
    let task = cx.spawn(async move |this, cx| {
        loop {
            // A missing folder is waited for in the closest one that exists.
            let candidates = listed.ancestors().take_while(|it| it.starts_with(&root));
            let watched = candidates.map(Path::to_owned).collect::<Vec<_>>();
            let started = cx
                .background_spawn(async move {
                    let folder = watched.iter().find(|folder| folder.is_dir())?;
                    let started = watch(folder, false);
                    started
                        .inspect_err(|error| eprintln!("cannot watch subagents: {error}"))
                        .ok()
                })
                .await;
            let files = cx
                .background_spawn({
                    let folder = listed.clone();
                    async move { agents::list(&folder) }
                })
                .await;
            if this
                .update(cx, |this, cx| this.loaded(&listed, files, cx))
                .is_err()
            {
                return;
            }
            let Some((_watch, mut changes)) = started else {
                return;
            };
            if changes.next().await.is_none() {
                return;
            }
        }
    });
    Scope {
        title,
        folder,
        files: Vec::new(),
        error: None,
        _watch: task,
    }
}

impl Render for AgentsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("agents")
            .debug_selector(|| "agents".into())
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .gap_4()
            .children(
                self.project
                    .as_ref()
                    .map(|scope| self.render_scope(scope, cx)),
            )
            .children(self.user.as_ref().map(|scope| self.render_scope(scope, cx)))
    }
}

struct AgentForm {
    folder: PathBuf,
    /// The file being edited.
    path: Option<PathBuf>,
    definition: Definition,
    name: Entity<InputState>,
    description: Entity<InputState>,
    tools: Entity<InputState>,
    model: Entity<InputState>,
    prompt: Entity<TextareaState>,
    error: Option<SharedString>,
}

impl AgentForm {
    fn new(
        folder: PathBuf,
        file: Option<(PathBuf, Definition)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (path, definition) = file.map(|(path, it)| (Some(path), it)).unwrap_or_default();
        let mut input = |value: Option<&String>, placeholder: &'static str| {
            let value = value.cloned().unwrap_or_default();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(value)
                    .placeholder(placeholder)
            })
        };
        let name = input(Some(&definition.name), "reviewer");
        let description = input(Some(&definition.description), "When Claude should use it");
        let tools = input(
            definition.tools.as_ref(),
            "All, or a list such as Read, Grep",
        );
        let model = input(definition.model.as_ref(), "The session's model");
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(6, 14)
                .placeholder("What the subagent does, and how")
                .default_value(definition.prompt.clone())
        });
        name.update(cx, |name, cx| name.focus(window, cx));
        Self {
            folder,
            path,
            definition,
            name,
            description,
            tools,
            model,
            prompt,
            error: None,
        }
    }
}

impl Form for AgentForm {
    fn save(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = |input: &Entity<InputState>, cx: &App| input.read(cx).value().trim().to_owned();
        let optional = |input, cx: &App| Some(text(input, cx)).filter(|text| !text.is_empty());
        self.definition.name = text(&self.name, cx);
        self.definition.description = text(&self.description, cx);
        self.definition.tools = optional(&self.tools, cx);
        self.definition.model = optional(&self.model, cx);
        self.definition.prompt = self.prompt.read(cx).value().to_string();
        let saved = agents::save(&self.folder, self.path.as_deref(), &self.definition);
        self.error = saved.err().map(Into::into);
        cx.notify();
        self.error.is_none()
    }
}

impl Render for AgentForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .debug_selector(|| "agent-form".into())
            .gap_3()
            .child(field("Name", Input::new(&self.name), cx))
            .child(field("Description", Input::new(&self.description), cx))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .child(field("Tools", Input::new(&self.tools), cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(field("Model", Input::new(&self.model), cx)),
                    ),
            )
            .child(field("Prompt", Textarea::new(&self.prompt), cx))
            .child(error_line(self.error.as_ref(), cx))
    }
}
