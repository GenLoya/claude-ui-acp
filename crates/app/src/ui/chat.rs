//! The chat of one session.

mod parts;

use std::{
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use domain::{
    chat::{
        Answer, Chat, Entry, Permission, PlanStatus, PlanStep, SessionState, ToolCall, ToolContent,
        ToolStatus,
    },
    form::FormAnswer,
};
use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, ExternalPaths,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled as _, Subscription,
    UniformListScrollHandle, Window, div, img, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    diff::{Diff, DiffFile, DiffHunkSeparator, DiffState},
    h_flex,
    message_scroller::{MessageScroller, MessageScrollerState},
    spinner::Spinner,
    text::{TextView, TextViewState},
    v_flex,
};
use similar::TextDiff;

use super::{
    input_bar::{InputBar, picture},
    question::Question,
};
use crate::{
    adapters::acp::Failure,
    session::{Phase, Session, SessionEvent},
};

/// The height after which a tool call's output or diff scrolls.
const MAX_BODY_HEIGHT: f32 = 400.;

/// A slower diff is cut short, and shows more lines as changed than needed.
const DIFF_TIMEOUT: Duration = Duration::from_millis(100);

pub enum ChatEvent {
    OpenFile(PathBuf),
    /// Open the session again, after it failed or needed a login.
    Retry,
}

/// What the view keeps for one chat entry.
#[derive(Default)]
struct Row {
    /// Whether the user opened or closed it. `None` is the default for its entry.
    open: Option<bool>,
    /// The Markdown of a message, a thought or a summary.
    text: Option<Entity<TextViewState>>,
    /// The pictures of a user message.
    images: Vec<Arc<gpui::Image>>,
    /// The inputs of a form that waits.
    question: Option<Entity<Question>>,
    /// What a command printed, by line, while it is shown open.
    output: Rc<Vec<SharedString>>,
    output_scroll: UniformListScrollHandle,
    /// The tool content that `bodies` was made from.
    content: Vec<ToolContent>,
    /// Made when the tool call is first shown open.
    bodies: Vec<Body>,
}

enum Body {
    Text(Entity<TextViewState>),
    Diff {
        path: PathBuf,
        state: Entity<DiffState>,
        lines: usize,
        hunks: usize,
    },
}

pub struct ChatView {
    session: Entity<Session>,
    /// One for each chat entry.
    rows: Vec<Row>,
    scroller: Entity<MessageScrollerState>,
    input: Entity<InputBar>,
    /// What to run in a terminal to log in.
    login_command: SharedString,
    _subscription: Subscription,
}

impl EventEmitter<ChatEvent> for ChatView {}

impl ChatView {
    pub fn new(
        session: Entity<Session>,
        login_command: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.subscribe(&session, |this, _, event, cx| match event {
            SessionEvent::Changed(range) => this.sync(range.clone(), cx),
            SessionEvent::StateChanged | SessionEvent::Opened { .. } | SessionEvent::Broken => {
                cx.notify()
            }
            SessionEvent::TitleChanged | SessionEvent::Usage(_) | SessionEvent::Notice(_) => {}
        });
        let mut this = Self {
            scroller: cx.new(|cx| MessageScrollerState::new(0, cx)),
            rows: Vec::new(),
            input: cx.new(|cx| InputBar::new(session.clone(), window, cx)),
            login_command,
            _subscription: subscription,
            session,
        };
        let entries = this.session.read(cx).chat().entries().len();
        this.sync(0..entries, cx);
        this
    }

    pub fn session(&self) -> &Entity<Session> {
        &self.session
    }

    /// Attaches the images among `paths` to the message, and mentions the other files.
    pub fn attach(&self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.add_files(paths, window, cx));
    }

    /// Puts the cursor in the message input.
    pub fn focus_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn sync(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let known = self.rows.len();
        self.rows.resize_with(known.max(range.end), Row::default);
        for index in range.clone() {
            self.sync_row(index, cx);
        }
        // A subagent's calls show in the card of the call that launched it.
        let chat = self.session.read(cx).chat();
        let parents: Vec<_> = range
            .clone()
            .flat_map(|index| ancestors(chat, index))
            .filter(|it| *it < known)
            .collect();
        let added = self.rows.len() - known;
        self.scroller.update(cx, |scroller, cx| {
            for parent in parents {
                scroller.remeasure_items(parent..parent + 1, cx);
            }
            if range.start < known {
                scroller.remeasure_items(range.start..range.end.min(known), cx);
            }
            if added > 0 {
                scroller.append(added, cx);
            }
        });
        cx.notify();
    }

    fn sync_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let session = self.session.clone();
        // A cheap handle would need the chat to be shared, so clone the one entry.
        let Some(entry) = session.read(cx).chat().entries().get(index).cloned() else {
            return;
        };
        let row = &mut self.rows[index];
        match entry {
            Entry::Agent(message) | Entry::Thought(message) => match &row.text {
                Some(text) => text.update(cx, |text, cx| text.set_text(&message.text, cx)),
                None => row.text = Some(markdown(&message.text, cx)),
            },
            Entry::Tool(tool) if row.is_open(&tool) => {
                if row.content != tool.content {
                    row.bodies = tool.content.iter().map(|it| body(it, cx)).collect();
                    row.content = tool.content;
                }
                let output = tool.output.as_ref().map_or("", |output| output.text());
                let lines: Vec<_> = output.lines().map(|line| line.to_owned().into()).collect();
                if lines.len() > row.output.len() {
                    row.output_scroll.scroll_to_bottom();
                }
                row.output = Rc::new(lines);
            }
            Entry::User(message) if row.images.len() != message.images.len() => {
                row.images = message.images.iter().map(picture).collect();
            }
            Entry::Compaction(compaction) if !compaction.summary.is_empty() => match &row.text {
                Some(text) => text.update(cx, |text, cx| text.set_text(&compaction.summary, cx)),
                None => row.text = Some(markdown(&compaction.summary, cx)),
            },
            Entry::Form(form) if form.answer != FormAnswer::Waiting => row.question = None,
            _ => {}
        }
    }

    fn toggle(&mut self, index: usize, open: bool, cx: &mut Context<Self>) {
        self.rows[index].open = Some(open);
        self.sync(index..index + 1, cx);
    }

    fn open_link(&self, url: &str, cx: &mut Context<Self>) {
        match link_target(url, self.session.read(cx).cwd()) {
            LinkTarget::Web => cx.open_url(url),
            LinkTarget::File(path) if path.is_file() => cx.emit(ChatEvent::OpenFile(path)),
            LinkTarget::File(_) => {}
        }
    }

    fn render_text(&self, text: &Entity<TextViewState>, cx: &Context<Self>) -> TextView {
        let this = cx.weak_entity();
        TextView::new(text)
            .selectable(true)
            .on_link_click(move |url, _, _, cx| {
                // The view is gone only when its window is closing.
                let _ = this.update(cx, |this, cx| this.open_link(url, cx));
            })
    }

    fn render_file_link(&self, id: String, path: &Path, cx: &Context<Self>) -> impl IntoElement {
        let label = path
            .strip_prefix(self.session.read(cx).cwd())
            .unwrap_or(path);
        let path = path.to_owned();
        let selector = id.clone();
        div().debug_selector(move || selector).child(
            Button::new(SharedString::from(id))
                .link()
                .xsmall()
                .label(label.display().to_string())
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(ChatEvent::OpenFile(path.clone()));
                })),
        )
    }

    /// A line that opens and closes what is below it.
    fn render_header(
        &self,
        index: usize,
        open: Option<bool>,
        content: impl IntoElement,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .id(("header", index))
            .debug_selector(move || format!("header-{index}"))
            .gap_2()
            .min_w_0()
            .text_sm()
            .child(content)
            .when_some(open, |header, open| {
                let icon = if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                };
                header
                    .cursor_pointer()
                    .child(
                        Icon::new(icon)
                            .xsmall()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(index, !open, cx)))
            })
    }

    /// Makes the inputs of a form the first time it shows.
    fn prepare_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.clone();
        let Some(Entry::Form(form)) = session.read(cx).chat().entries().get(index) else {
            return;
        };
        let form = form.clone();
        if let Some(row) = self.rows.get_mut(index)
            && form.answer == FormAnswer::Waiting
            && row.question.is_none()
        {
            row.question = Some(cx.new(|cx| Question::new(session, form, window, cx)));
        }
    }

    fn render_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let (Some(entry), Some(row)) = (
            self.session.read(cx).chat().entries().get(index),
            self.rows.get(index),
        ) else {
            return div().into_any_element();
        };
        if matches!(entry, Entry::Tool(tool) if tool.parent.is_some())
            && self.session.read(cx).chat().parent(index).is_some()
        {
            return div().into_any_element();
        }
        let muted = cx.theme().muted_foreground;
        let content = match entry {
            Entry::User(message) => div()
                .px_3()
                .py_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().secondary)
                .child(message.text.clone())
                .when(!row.images.is_empty(), |card| {
                    let images = row.images.len();
                    card.child(
                        h_flex()
                            .debug_selector(move || format!("images-{index}-{images}"))
                            .flex_wrap()
                            .gap_2()
                            .children(
                                row.images
                                    .iter()
                                    .map(|image| img(image.clone()).max_h(px(240.)).max_w_full()),
                            ),
                    )
                })
                .into_any_element(),
            Entry::Agent(_) => div()
                .children(row.text.as_ref().map(|text| self.render_text(text, cx)))
                .into_any_element(),
            Entry::Thought(message) => {
                let open = row.open.unwrap_or(false);
                let has_text = !message.text.trim().is_empty();
                let title = div().text_color(muted).child("Thinking");
                v_flex()
                    .gap_2()
                    .child(self.render_header(index, has_text.then_some(open), title, cx))
                    .children(row.text.as_ref().filter(|_| open && has_text).map(|text| {
                        div()
                            .debug_selector(move || format!("body-{index}"))
                            .pl_3()
                            .border_l_2()
                            .border_color(cx.theme().border)
                            .text_sm()
                            .text_color(muted)
                            .child(self.render_text(text, cx))
                    }))
                    .into_any_element()
            }
            Entry::Tool(tool) => self.render_tool(index, tool, row, cx).into_any_element(),
            Entry::Plan(steps) => render_plan(steps, cx).into_any_element(),
            Entry::Permission(permission) => match permission_result(permission) {
                Some(result) => div()
                    .text_sm()
                    .text_color(muted)
                    .child(result)
                    .into_any_element(),
                None => self
                    .render_permission(index, permission, cx)
                    .into_any_element(),
            },
            Entry::Form(form) => match &row.question {
                Some(question) => question.clone().into_any_element(),
                None => parts::render_answers(index, form, cx).into_any_element(),
            },
            Entry::Compaction(compaction) => self
                .render_compaction(index, compaction, row, cx)
                .into_any_element(),
            Entry::Cancelled => div()
                .text_sm()
                .text_color(muted)
                .child("Stopped")
                .into_any_element(),
            Entry::Error(reason) => div()
                .text_sm()
                .text_color(cx.theme().danger)
                .child(reason.clone())
                .into_any_element(),
        };
        div()
            .debug_selector(move || format!("entry-{index}"))
            .w_full()
            .max_w(px(820.))
            .mx_auto()
            .pb_3()
            .child(content)
            .into_any_element()
    }

    fn render_tool(
        &self,
        index: usize,
        tool: &ToolCall,
        row: &Row,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let open = row.is_open(tool);
        let exit_code = tool.output.as_ref().and_then(|output| output.exit_code);
        let exit_code = exit_code.filter(|code| *code != 0);
        let has_output = tool.output.as_ref().is_some_and(|it| !it.text().is_empty());
        let title = h_flex()
            .gap_2()
            .min_w_0()
            .child(status_icon(tool.status, cx))
            .children(tool.subagent.clone().map(|kind| {
                div()
                    .flex_none()
                    .text_color(cx.theme().muted_foreground)
                    .child(kind)
            }))
            .child(
                div()
                    .min_w_0()
                    .when(!open, |title| title.truncate())
                    .child(tool.title.clone()),
            )
            .children(exit_code.map(|code| {
                div()
                    .debug_selector(move || format!("exit-code-{index}-{code}"))
                    .flex_none()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(format!("exit code {code}"))
            }));
        let chat = self.session.read(cx).chat();
        let has_children = chat.children(&tool.id).next().is_some();
        // An open diff names its own file.
        let files = tool.locations.iter().enumerate().filter(|(_, path)| {
            !row.bodies.iter().any(|body| {
                open && matches!(body, Body::Diff { path: shown, .. } if shown == *path)
            })
        });
        v_flex()
            .px_3()
            .py_2()
            .gap_1()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .child(self.render_header(
                index,
                (!tool.content.is_empty() || has_children || has_output).then_some(open),
                title,
                cx,
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_2()
                    .children(files.map(|(file, path)| {
                        self.render_file_link(format!("file-{index}-{file}"), path, cx)
                    })),
            )
            .when(open && has_children, |card| {
                card.child(
                    div()
                        .debug_selector(move || format!("activity-{index}"))
                        .child(render_children(chat, &tool.id, cx)),
                )
            })
            .when(open && has_output, |card| {
                card.child(self.render_output(index, tool, row, cx))
            })
            .when(open && !row.bodies.is_empty(), |card| {
                card.child(
                    v_flex()
                        .debug_selector(move || format!("body-{index}"))
                        .gap_2()
                        .children(
                            row.bodies
                                .iter()
                                .enumerate()
                                .map(|(part, body)| self.render_body(index, part, body, cx)),
                        ),
                )
            })
    }

    fn render_permission(
        &self,
        index: usize,
        permission: &Permission,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        // The card of the tool call cuts a long command short.
        let request = self.session.read(cx).chat().tool(&permission.tool_id);
        v_flex()
            .debug_selector(move || format!("permission-{index}"))
            .px_3()
            .py_2()
            .gap_2()
            .text_sm()
            .border_1()
            .border_color(cx.theme().warning)
            .rounded(cx.theme().radius)
            .child("Claude asks for your permission")
            .children(request.map(|tool| {
                div()
                    .id(("permission-request", index))
                    .max_h(px(MAX_BODY_HEIGHT))
                    .overflow_y_scroll()
                    .px_2()
                    .py_1()
                    .bg(cx.theme().secondary)
                    .rounded(cx.theme().radius)
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(tool.title.clone())
            }))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .children(
                        permission
                            .options
                            .iter()
                            .enumerate()
                            .map(|(number, option)| {
                                let id = SharedString::from(format!("answer-{index}-{number}"));
                                let selector = id.to_string();
                                let (permission, choice) =
                                    (permission.id.clone(), option.id.clone());
                                div().debug_selector(move || selector).child(
                                    Button::new(id)
                                        .small()
                                        .when(option.allows, |button| button.primary())
                                        .label(option.name.clone())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.session
                                                .read(cx)
                                                .answer(permission.clone(), choice.clone());
                                        })),
                                )
                            }),
                    ),
            )
    }

    fn render_body(
        &self,
        index: usize,
        part: usize,
        body: &Body,
        cx: &Context<Self>,
    ) -> AnyElement {
        match body {
            Body::Text(text) => div()
                .id(SharedString::from(format!("output-{index}-{part}")))
                .max_h(px(MAX_BODY_HEIGHT))
                .overflow_y_scroll()
                .text_sm()
                .child(self.render_text(text, cx))
                .into_any_element(),
            Body::Diff {
                path,
                state,
                lines,
                hunks,
            } => {
                // The diff fills its parent, so its height comes from its lines.
                let line_height = f32::from(cx.theme().mono_font_size) * 1.6;
                let separators = *hunks as f32 * 4.;
                let borders = 2.;
                let height = *lines as f32 * line_height + separators + borders;
                v_flex()
                    .child(h_flex().child(self.render_file_link(
                        format!("diff-file-{index}-{part}"),
                        path,
                        cx,
                    )))
                    .child(
                        div().h(px(height.min(MAX_BODY_HEIGHT))).child(
                            Diff::new(state)
                                .header_visible(false)
                                // An edit has only the replaced text, not where it is.
                                .line_number(false)
                                .hunk_separator(DiffHunkSeparator::Simple),
                        ),
                    )
                    .into_any_element()
            }
        }
    }

    /// Why the session cannot go on.
    fn render_problem(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let code = |id: &'static str, text: SharedString| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .max_h(px(200.))
                .overflow_y_scroll()
                .px_2()
                .py_1()
                .rounded(cx.theme().radius)
                .bg(cx.theme().secondary)
                .text_xs()
                .font_family(cx.theme().mono_font_family.clone())
                .child(text)
        };
        let problem = v_flex()
            .debug_selector(|| "problem".into())
            .m_3()
            .p_3()
            .gap_2()
            .text_sm()
            .border_1()
            .rounded(cx.theme().radius);
        let problem = match self.session.read(cx).phase() {
            Phase::Opening | Phase::Open => return None,
            Phase::LoginRequired => {
                let command = self.login_command.clone();
                problem
                    .border_color(cx.theme().warning)
                    .child("Claude Code needs a login. Run this in a terminal, then try again:")
                    .child(code("login-command", command.clone()))
                    .child(h_flex().child(
                        Button::new("copy-login").small().label("Copy").on_click(
                            move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    command.to_string(),
                                ));
                            },
                        ),
                    ))
            }
            Phase::Failed(Failure {
                command,
                message,
                stderr,
            }) => problem
                .border_color(cx.theme().danger)
                .child("Claude Code stopped working. The app ran:")
                .child(code("failed-command", command.clone().into()))
                .child(code("failed-message", message.clone().into()))
                .when(!stderr.is_empty(), |problem| {
                    problem.child(code("failed-stderr", stderr.clone().into()))
                }),
        };
        Some(
            problem.child(
                h_flex().child(
                    div().debug_selector(|| "retry".into()).child(
                        Button::new("retry")
                            .primary()
                            .small()
                            .label("Try again")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Retry))),
                    ),
                ),
            ),
        )
    }

    fn render_activity(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let session = self.session.read(cx);
        let (icon, text) = match session.chat().state() {
            _ if *session.phase() == Phase::Opening => (
                Spinner::new().xsmall().into_any_element(),
                "Starting Claude Code…",
            ),
            SessionState::Working => (Spinner::new().xsmall().into_any_element(), "Working…"),
            SessionState::NeedsYou => (
                Icon::new(IconName::CircleAlert).xsmall().into_any_element(),
                "Needs your answer",
            ),
            SessionState::Idle | SessionState::Done | SessionState::Failed => return None,
        };
        Some(
            h_flex()
                .debug_selector(|| "activity".into())
                .px_4()
                .py_2()
                .gap_2()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(icon)
                .child(text),
        )
    }
}

impl Render for ChatView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_row = cx.processor(|this, index, window, cx| {
            this.prepare_row(index, window, cx);
            this.render_row(index, cx)
        });
        v_flex()
            .size_full()
            .drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(cx.theme().drop_target))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.attach(paths.paths().to_vec(), window, cx);
            }))
            .child(
                div().flex_1().min_h_0().child(
                    // A hidden row must not leave a gap.
                    MessageScroller::new("chat", self.scroller.clone(), render_row)
                        .with_row_style(StyleRefinement::default().pb_0()),
                ),
            )
            .children(self.render_activity(cx))
            .children(self.render_problem(cx))
            .children(self.render_notices(cx))
            .child(self.input.clone())
    }
}

impl Row {
    /// An edit shows its diff unless the user closes it.
    fn is_open(&self, tool: &ToolCall) -> bool {
        self.open.unwrap_or_else(|| {
            if tool.subagent.is_some() {
                // Its activity shows while it works, and then only its state.
                return !tool.status.is_finished();
            }
            // What a command prints shows while it runs.
            let runs = tool.output.is_some() && !tool.status.is_finished();
            let is_diff = |content: &ToolContent| matches!(content, ToolContent::Diff { .. });
            runs || tool.content.iter().any(is_diff)
        })
    }
}

/// The calls that launched the subagent of the call at `index`, and theirs.
fn ancestors(chat: &Chat, index: usize) -> impl Iterator<Item = usize> {
    // Each call comes after the one that launched it.
    std::iter::successors(chat.parent(index), |parent| {
        chat.parent(*parent).filter(|next| next < parent)
    })
}

/// One line for each call that a subagent made.
fn render_children(chat: &Chat, id: &str, cx: &App) -> AnyElement {
    v_flex()
        .gap_1()
        .pl_3()
        .border_l_2()
        .border_color(cx.theme().border)
        .text_sm()
        .children(chat.children(id).filter(|tool| tool.id != id).map(|tool| {
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .min_w_0()
                        .child(status_icon(tool.status, cx))
                        .child(div().min_w_0().truncate().child(tool.title.clone())),
                )
                .when(tool.subagent.is_some(), |line| {
                    line.child(render_children(chat, &tool.id, cx))
                })
        }))
        .into_any_element()
}

fn markdown(text: &str, cx: &mut App) -> Entity<TextViewState> {
    cx.new(|cx| TextViewState::markdown(text, cx))
}

fn body(content: &ToolContent, cx: &mut App) -> Body {
    match content {
        ToolContent::Text(text) => Body::Text(markdown(text, cx)),
        ToolContent::Diff { path, old, new } => {
            let patch = patch(path, old.as_deref(), new);
            let hunks = patch.lines().filter(|line| line.starts_with("@@")).count();
            let lines = patch.lines().skip(2).count() - hunks;
            match DiffFile::parse(&patch) {
                Ok(files) if lines > 0 => Body::Diff {
                    path: path.clone(),
                    state: cx.new(|cx| DiffState::new(files, cx)),
                    lines,
                    hunks,
                },
                Ok(_) => Body::Text(markdown("No changes", cx)),
                Err(error) => Body::Text(markdown(
                    &format!("Cannot show the diff: {}", error.message()),
                    cx,
                )),
            }
        }
    }
}

/// A unified diff. Its file name has only the extension of `path`, which selects
/// the syntax colors: a full path could need quoting.
fn patch(path: &Path, old: Option<&str>, new: &str) -> String {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| extension.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("txt");
    let before = if old.is_some() {
        format!("a/file.{extension}")
    } else {
        "/dev/null".into()
    };
    TextDiff::configure()
        .timeout(DIFF_TIMEOUT)
        .diff_lines(old.unwrap_or_default(), new)
        .unified_diff()
        .missing_newline_hint(false)
        .header(&before, &format!("b/file.{extension}"))
        .to_string()
}

fn status_icon(status: ToolStatus, cx: &App) -> AnyElement {
    let icon = |name, color| {
        Icon::new(name)
            .xsmall()
            .text_color(color)
            .into_any_element()
    };
    match status {
        ToolStatus::Pending | ToolStatus::Running => Spinner::new().xsmall().into_any_element(),
        ToolStatus::Done => icon(IconName::Check, cx.theme().success),
        ToolStatus::Failed => icon(IconName::CircleX, cx.theme().danger),
        ToolStatus::Cancelled => icon(IconName::Minus, cx.theme().muted_foreground),
    }
}

fn render_plan(steps: &[PlanStep], cx: &App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .text_sm()
        .children(steps.iter().map(|step| {
            let icon = match step.status {
                PlanStatus::Pending => status_icon(ToolStatus::Cancelled, cx),
                PlanStatus::Running => status_icon(ToolStatus::Running, cx),
                PlanStatus::Done => status_icon(ToolStatus::Done, cx),
            };
            h_flex()
                .gap_2()
                .when(step.status == PlanStatus::Done, |step| {
                    step.text_color(cx.theme().muted_foreground)
                })
                .child(icon)
                .child(div().min_w_0().child(step.text.clone()))
        }))
}

/// `None` while the request waits for an answer.
fn permission_result(permission: &Permission) -> Option<String> {
    Some(match &permission.answer {
        Answer::Waiting => return None,
        Answer::Chosen(id) => {
            let option = permission.options.iter().find(|option| option.id == *id);
            format!("You answered: {}", option.map_or(id, |option| &option.name))
        }
        Answer::Cancelled => "Permission request cancelled".into(),
    })
}

#[derive(Debug, PartialEq)]
enum LinkTarget {
    Web,
    File(PathBuf),
}

/// Anything but a web or mail address is a file, such as `src/a.rs#L10` or `src/a.rs:10:2`.
fn link_target(url: &str, cwd: &Path) -> LinkTarget {
    if ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
    {
        return LinkTarget::Web;
    }
    let path = url.strip_prefix("file://").unwrap_or(url);
    let mut path = path.split_once('#').map_or(path, |(path, _)| path);
    while let Some((file, line)) = path.rsplit_once(':')
        && !line.is_empty()
        && line.chars().all(|c| c.is_ascii_digit())
    {
        path = file;
    }
    LinkTarget::File(cwd.join(path.replace("%20", " ")))
}

#[cfg(test)]
mod tests {
    use domain::chat::{Message, PermissionOption, ToolUpdate, TurnEnd, Update};
    use domain::{
        chat::{CompactionStatus, OutputUpdate},
        form::{Field, Form, FormChoice, Kind, Value},
    };
    use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
    use gpui::{ListOffset, Modifiers, TestAppContext, VisualTestContext, size};

    use super::*;
    use crate::adapters::acp::{AgentNotice, Command, Event, Severity};

    #[test]
    fn links_lead_to_the_web_or_to_a_file() {
        let target = |url| link_target(url, Path::new("/work"));
        let file = |path: &str| LinkTarget::File(path.into());
        assert_eq!(target("https://a.dev/x:1"), LinkTarget::Web);
        assert_eq!(target("src/a.rs"), file("/work/src/a.rs"));
        assert_eq!(target("src/a.rs#L10"), file("/work/src/a.rs"));
        assert_eq!(target("/other/a%20b.rs:10:2"), file("/other/a b.rs"));
        assert_eq!(target("file:///work/a.rs"), file("/work/a.rs"));
        // Never handed to the system.
        assert_eq!(target("vscode://run"), file("/work/vscode://run"));
    }

    #[test]
    fn patches_parse_whatever_the_path_and_text() {
        for (path, old, new, changes) in [
            ("/w/a b\"c.rs", Some("one"), "two", (1, 1)),
            ("/w/no-extension", None, "a\nb\n", (2, 0)),
            ("/w/x.ta\tb", Some("--- a\n+++ b\n"), "", (0, 2)),
        ] {
            let files = DiffFile::parse(&patch(Path::new(path), old, new)).unwrap();
            let [file] = &files[..] else { panic!("{path}") };
            assert_eq!((file.additions(), file.deletions()), changes, "{path}");
        }
    }

    fn settle(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let center = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_click(center, Modifiers::default());
        settle(cx);
    }

    struct Opened {
        files: Vec<PathBuf>,
        commands: UnboundedReceiver<Command>,
        _subscription: Option<Subscription>,
    }

    fn open(
        cx: &mut TestAppContext,
    ) -> (
        UnboundedSender<Event>,
        Entity<ChatView>,
        Entity<Opened>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_component::init);
        let (events, receiver) = unbounded();
        let (sender, commands) = unbounded();
        let session = cx.new(|cx| Session::new("/work".into(), sender, receiver, cx));
        let (view, cx) =
            cx.add_window_view(|window, cx| ChatView::new(session, "login".into(), window, cx));
        let opened = cx.new(|_| Opened {
            files: Vec::new(),
            commands,
            _subscription: None,
        });
        opened.update(cx, |opened, cx| {
            opened._subscription = Some(cx.subscribe(&view, |this: &mut Opened, _, event, _| {
                if let ChatEvent::OpenFile(path) = event {
                    this.files.push(path.clone());
                }
            }));
        });
        cx.simulate_resize(size(px(900.), px(700.)));
        settle(cx);
        (events, view, opened, cx)
    }

    fn chunk(text: &str) -> Message {
        Message {
            id: Some("m".into()),
            text: text.into(),
            images: Vec::new(),
        }
    }

    #[gpui::test]
    fn shows_a_turn_as_it_arrives(cx: &mut TestAppContext) {
        let (events, view, opened, cx) = open(cx);
        let send = |update, cx: &mut VisualTestContext| {
            events.unbounded_send(Event::Chat(update)).unwrap();
            settle(cx);
        };
        assert!(cx.debug_bounds("activity").is_some(), "it is starting");
        events
            .unbounded_send(Event::Opened {
                session_id: "s".into(),
            })
            .unwrap();
        settle(cx);
        assert!(cx.debug_bounds("activity").is_none());

        send(Update::PromptSent("hi".into()), cx);
        assert!(cx.debug_bounds("activity").is_some());

        // Thoughts stay closed until clicked.
        send(Update::ThoughtChunk(chunk("hmm")), cx);
        assert!(cx.debug_bounds("body-1").is_none());
        click(cx, "header-1");
        assert!(cx.debug_bounds("body-1").is_some());

        // Streamed text grows one message.
        send(Update::AgentChunk(chunk("one\n\n")), cx);
        let short = cx.debug_bounds("entry-2").unwrap().size.height;
        send(Update::AgentChunk(chunk("two\n\nthree")), cx);
        assert!(cx.debug_bounds("entry-2").unwrap().size.height > short);
        assert_eq!(view.read_with(cx, |view, _| view.rows.len()), 3);

        // An edit shows its diff, and its file opens.
        let edit = ToolUpdate {
            id: "t".into(),
            title: Some("Edit a.rs".into()),
            locations: Some(vec!["/work/a.rs".into()]),
            ..Default::default()
        };
        send(Update::Tool(edit), cx);
        assert!(cx.debug_bounds("body-3").is_none());
        let diff = ToolContent::Diff {
            path: "/work/a.rs".into(),
            old: Some("one".into()),
            new: "two".into(),
        };
        send(
            Update::Tool(ToolUpdate {
                id: "t".into(),
                status: Some(ToolStatus::Done),
                content: Some(vec![diff]),
                ..Default::default()
            }),
            cx,
        );
        assert!(cx.debug_bounds("body-3").is_some());
        click(cx, "diff-file-3-0");
        assert_eq!(
            opened.read_with(cx, |opened, _| opened.files.clone()),
            [Path::new("/work/a.rs")]
        );
        click(cx, "header-3");
        assert!(cx.debug_bounds("body-3").is_none());
        click(cx, "file-3-0");
        assert_eq!(opened.read_with(cx, |opened, _| opened.files.len()), 2);

        // A new plan replaces the one shown.
        let step = |text: &str| PlanStep {
            text: text.into(),
            status: PlanStatus::Running,
        };
        send(Update::Plan(vec![step("a")]), cx);
        let short = cx.debug_bounds("entry-4").unwrap().size.height;
        send(Update::Plan(vec![step("a"), step("b")]), cx);
        assert!(cx.debug_bounds("entry-4").unwrap().size.height > short);
        assert!(cx.debug_bounds("entry-5").is_none());

        send(Update::TurnEnded(TurnEnd::Done), cx);
        assert!(cx.debug_bounds("activity").is_none());
        // What the user closed stays closed.
        assert!(cx.debug_bounds("body-3").is_none());
    }

    #[gpui::test]
    fn a_subagent_holds_its_calls_and_closes_when_done(cx: &mut TestAppContext) {
        let (events, _, _, cx) = open(cx);
        let tool =
            |id: &str, status, cx: &mut VisualTestContext, change: &dyn Fn(&mut ToolUpdate)| {
                let mut update = ToolUpdate {
                    id: id.into(),
                    title: Some(id.into()),
                    status: Some(status),
                    ..Default::default()
                };
                change(&mut update);
                events
                    .unbounded_send(Event::Chat(Update::Tool(update)))
                    .unwrap();
                settle(cx);
            };
        let height = |entry: &'static str, cx: &mut VisualTestContext| {
            cx.debug_bounds(entry)
                .map_or(px(0.), |bounds| bounds.size.height)
        };
        let launch = |update: &mut ToolUpdate| update.subagent = Some("Explore".into());
        let child = |update: &mut ToolUpdate| update.parent = Some("agent".into());
        tool("agent", ToolStatus::Running, cx, &launch);
        let alone = height("entry-0", cx);
        tool("read", ToolStatus::Running, cx, &child);
        tool("grep", ToolStatus::Running, cx, &child);
        assert!(cx.debug_bounds("activity-0").is_some());
        assert!(height("entry-0", cx) > alone);
        // The calls are only inside the subagent's card, and leave no gap.
        assert_eq!(
            (height("entry-1", cx), height("entry-2", cx)),
            (px(0.), px(0.))
        );

        tool("agent", ToolStatus::Done, cx, &|update| {
            update.content = Some(vec![ToolContent::Text("report".into())]);
        });
        assert!(cx.debug_bounds("activity-0").is_none() && cx.debug_bounds("body-0").is_none());
        click(cx, "header-0");
        assert!(cx.debug_bounds("activity-0").is_some() && cx.debug_bounds("body-0").is_some());
    }

    #[gpui::test]
    fn follows_the_end_until_the_user_scrolls_up(cx: &mut TestAppContext) {
        let (events, view, _, cx) = open(cx);
        let say = |text: &str, cx: &mut VisualTestContext| {
            events
                .unbounded_send(Event::Chat(Update::AgentChunk(chunk(text))))
                .unwrap();
            settle(cx);
        };
        let top = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, cx| view.scroller.read(cx).logical_scroll_top())
        };
        events
            .unbounded_send(Event::Chat(Update::PromptSent("hi".into())))
            .unwrap();
        say(&"line\n\n".repeat(100), cx);
        let before = top(cx).offset_in_item;
        say(&"line\n\n".repeat(100), cx);
        let after = top(cx).offset_in_item;
        assert!(after > before && before > px(0.), "{before} {after}");

        view.update(cx, |view, cx| {
            view.scroller.update(cx, |scroller, cx| {
                let start = ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.),
                };
                scroller.scroll_to_offset(start, cx);
            });
        });
        settle(cx);
        say(&"line\n\n".repeat(100), cx);
        assert_eq!((top(cx).item_ix, top(cx).offset_in_item), (0, px(0.)));
    }

    #[gpui::test]
    fn answers_a_permission_with_the_chosen_option(cx: &mut TestAppContext) {
        let (events, _, opened, cx) = open(cx);
        let send = |update, cx: &mut VisualTestContext| {
            events.unbounded_send(Event::Chat(update)).unwrap();
            settle(cx);
        };
        let option = |id: &str, allows| PermissionOption {
            id: id.into(),
            name: id.into(),
            allows,
        };
        let request = |id: &str| Update::PermissionRequested {
            id: id.into(),
            tool: ToolUpdate {
                id: id.into(),
                title: Some("make".into()),
                ..Default::default()
            },
            options: vec![option("yes", true), option("no", false)],
        };
        let answer = |id: &str, option: &str| Command::Answer {
            id: id.into(),
            option: option.into(),
        };
        let sent = |cx: &mut VisualTestContext| {
            opened.update(cx, |opened, _| opened.commands.try_recv().ok())
        };
        send(Update::PromptSent("hi".into()), cx);
        send(request("a"), cx);
        send(request("b"), cx);

        // Two requests at once are answered on their own, in any order.
        click(cx, "answer-4-1");
        assert_eq!(sent(cx), Some(answer("b", "no")));
        send(
            Update::PermissionAnswered {
                id: "b".into(),
                option: "no".into(),
            },
            cx,
        );
        assert!(cx.debug_bounds("permission-4").is_none());
        assert!(cx.debug_bounds("permission-2").is_some());

        click(cx, "answer-2-0");
        assert_eq!(sent(cx), Some(answer("a", "yes")));
        assert_eq!(sent(cx), None);

        // Nothing can be answered after the turn ends.
        send(Update::TurnEnded(TurnEnd::Cancelled), cx);
        assert!(cx.debug_bounds("permission-2").is_none());
    }

    #[gpui::test]
    fn shows_what_a_command_prints_while_it_runs(cx: &mut TestAppContext) {
        let (events, view, _, cx) = open(cx);
        let tool = |output: &str, exit_code, status, cx: &mut VisualTestContext| {
            let update = ToolUpdate {
                id: "t".into(),
                title: Some("make".into()),
                status: Some(status),
                output: Some(OutputUpdate::Append(output.into())),
                exit_code,
                ..Default::default()
            };
            events
                .unbounded_send(Event::Chat(Update::Tool(update)))
                .unwrap();
            settle(cx);
        };
        tool("# one\n", None, ToolStatus::Running, cx);
        assert!(cx.debug_bounds("output-0-1").is_some());
        tool("\x1b[31m*two*\x1b[0m\n", None, ToolStatus::Running, cx);
        assert!(cx.debug_bounds("output-0-2").is_some());
        // What looks like Markdown stays as it was printed.
        let lines = view.read_with(cx, |view, _| view.rows[0].output.clone());
        assert_eq!(&lines[..], ["# one", "*two*"]);

        tool("", Some(2), ToolStatus::Failed, cx);
        assert!(cx.debug_bounds("exit-code-0-2").is_some());
        assert!(
            cx.debug_bounds("output-0-2").is_none(),
            "it closes when it ends"
        );
        click(cx, "header-0");
        assert!(cx.debug_bounds("output-0-2").is_some());

        // A long output has a fixed height, and draws only a part.
        tool(&"line\n".repeat(50_000), None, ToolStatus::Failed, cx);
        let height = cx.debug_bounds("output-0-50002").unwrap().size.height;
        assert!(height < px(MAX_BODY_HEIGHT + 20.));
    }

    #[gpui::test]
    fn shows_compactions_notices_and_images(cx: &mut TestAppContext) {
        let (events, view, _, cx) = open(cx);
        let send = |event, cx: &mut VisualTestContext| {
            events.unbounded_send(event).unwrap();
            settle(cx);
        };
        let compaction = |status, error: Option<&str>| {
            Event::Chat(Update::Compaction {
                id: "c".into(),
                status,
                summary: None,
                error: error.map(Into::into),
            })
        };
        send(compaction(CompactionStatus::Running, None), cx);
        assert!(cx.debug_bounds("compaction-Running-0").is_some());
        let summary = Update::CompactionSummary {
            id: "c".into(),
            text: "kept".into(),
        };
        send(Event::Chat(summary), cx);
        send(compaction(CompactionStatus::Done, None), cx);
        assert!(cx.debug_bounds("compaction-Done-0").is_some());
        assert!(cx.debug_bounds("body-0").is_none());
        click(cx, "header-0");
        assert!(cx.debug_bounds("body-0").is_some());
        send(compaction(CompactionStatus::Failed, Some("no room")), cx);
        assert!(cx.debug_bounds("compaction-error-0").is_some());

        let notice = |severity| {
            Event::AgentNotice(AgentNotice {
                severity,
                title: "MCP server unavailable".into(),
                description: Some("It did not start".into()),
            })
        };
        send(notice(Severity::Warning), cx);
        send(notice(Severity::Error), cx);
        assert!(cx.debug_bounds("notice-warning-0").is_some());
        assert!(cx.debug_bounds("notice-error-1").is_some());
        click(cx, "dismiss-0");
        assert!(cx.debug_bounds("notice-error-0").is_some());
        assert!(cx.debug_bounds("notice-error-1").is_none());
        assert_eq!(view.read_with(cx, |view, _| view.rows.len()), 1);

        let image = domain::image::Image::new(b"GIF89a".to_vec()).unwrap();
        let message = Message {
            images: vec![image.clone(), image],
            ..Message::default()
        };
        send(Event::Chat(Update::PromptSent(message)), cx);
        assert!(cx.debug_bounds("images-1-2").is_some());
    }

    #[gpui::test]
    fn answers_a_form_with_choices_and_text(cx: &mut TestAppContext) {
        let (events, _, opened, cx) = open(cx);
        let send = |update, cx: &mut VisualTestContext| {
            events.unbounded_send(Event::Chat(update)).unwrap();
            settle(cx);
        };
        let sent = |cx: &mut VisualTestContext| {
            opened.update(cx, |opened, _| opened.commands.try_recv().ok())
        };
        let choices = || {
            ["a", "b"]
                .map(|value| FormChoice {
                    value: value.into(),
                    title: value.to_uppercase(),
                    description: Some("why".into()),
                })
                .to_vec()
        };
        let field = |key: &str, required, kind| Field {
            key: key.into(),
            title: None,
            description: None,
            required,
            kind,
        };
        let form = |id: &str| {
            let (default, min, max) = (Vec::new(), None, None);
            Update::FormRequested(Form {
                id: id.into(),
                message: "Which?".into(),
                fields: vec![
                    field(
                        "one",
                        true,
                        Kind::One {
                            choices: choices(),
                            default: None,
                        },
                    ),
                    field(
                        "many",
                        false,
                        Kind::Many {
                            choices: choices(),
                            default,
                            min,
                            max,
                        },
                    ),
                    field("sure", false, Kind::Bool { default: None }),
                    field(
                        "note",
                        false,
                        Kind::Text {
                            default: None,
                            min_length: None,
                            max_length: None,
                            pattern: None,
                            format: None,
                        },
                    ),
                ],
                answer: FormAnswer::Waiting,
            })
        };
        send(Update::PromptSent("hi".into()), cx);
        send(form("1"), cx);
        click(cx, "send-form-1");
        assert!(cx.debug_bounds("error-one").is_some());
        assert_eq!(sent(cx), None, "a required field is empty");

        // One choice replaces the other, and several add up.
        click(cx, "pick-one-a");
        click(cx, "pick-one-b");
        click(cx, "pick-many-a");
        click(cx, "pick-many-b");
        click(cx, "pick-sure-No");
        click(cx, "field-note");
        let bounds = cx.debug_bounds("field-note").unwrap();
        let input = gpui::point(bounds.left() + px(40.), bounds.bottom() - px(14.));
        cx.simulate_click(input, Modifiers::default());
        settle(cx);
        cx.simulate_input("other");
        settle(cx);
        click(cx, "send-form-1");
        let values = [
            ("one", Value::Text("b".into())),
            ("many", Value::Many(vec!["a".into(), "b".into()])),
            ("sure", Value::Bool(false)),
            ("note", Value::Text("other".into())),
        ];
        let values = values.map(|(key, value)| (key.to_owned(), value));
        let answer = FormAnswer::Sent(values.into_iter().collect());
        let id = "1".to_owned();
        let expected = Command::AnswerForm {
            id: id.clone(),
            answer: answer.clone(),
        };
        assert_eq!(sent(cx), Some(expected));
        send(Update::FormAnswered { id, answer }, cx);
        assert!(cx.debug_bounds("answers-sent-1").is_some());
        assert!(cx.debug_bounds("form-1").is_none());

        send(form("2"), cx);
        click(cx, "skip-2");
        let (id, answer) = ("2".to_owned(), FormAnswer::Skipped);
        assert_eq!(sent(cx), Some(Command::AnswerForm { id, answer }));
        send(Update::TurnEnded(TurnEnd::Cancelled), cx);
        assert!(cx.debug_bounds("answers-cancelled-2").is_some());
    }
}
