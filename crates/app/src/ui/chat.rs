//! The chat of one session.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    time::Duration,
};

use domain::chat::{
    Answer, Entry, Permission, PlanStatus, PlanStep, SessionState, ToolCall, ToolContent,
    ToolStatus,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, px,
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

use super::input_bar::InputBar;
use crate::session::{Session, SessionEvent};

/// The height after which a tool call's output or diff scrolls.
const MAX_BODY_HEIGHT: f32 = 400.;

/// A slower diff is cut short, and shows more lines as changed than needed.
const DIFF_TIMEOUT: Duration = Duration::from_millis(100);

pub enum ChatEvent {
    OpenFile(PathBuf),
}

/// What the view keeps for one chat entry.
#[derive(Default)]
struct Row {
    /// Whether the user opened or closed it. `None` is the default for its entry.
    open: Option<bool>,
    /// The Markdown of a message or thought.
    text: Option<Entity<TextViewState>>,
    /// The tool content that `bodies` was made from.
    content: Vec<ToolContent>,
    /// Made when the tool call is first shown open.
    bodies: Vec<Body>,
}

enum Body {
    Text(Entity<TextViewState>),
    Diff { path: PathBuf, state: Entity<DiffState>, lines: usize, hunks: usize },
}

pub struct ChatView {
    session: Entity<Session>,
    /// One for each chat entry.
    rows: Vec<Row>,
    scroller: Entity<MessageScrollerState>,
    input: Entity<InputBar>,
    _subscription: Subscription,
}

impl EventEmitter<ChatEvent> for ChatView {}

impl ChatView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&session, |this, _, event, cx| match event {
            SessionEvent::Changed(range) => this.sync(range.clone(), cx),
            SessionEvent::StateChanged => cx.notify(),
            SessionEvent::Opened { .. } | SessionEvent::Notice(_) | SessionEvent::Failed(_) => {}
        });
        let mut this = Self {
            scroller: cx.new(|cx| MessageScrollerState::new(0, cx)),
            rows: Vec::new(),
            input: cx.new(|cx| InputBar::new(session.clone(), window, cx)),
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
        let added = self.rows.len() - known;
        self.scroller.update(cx, |scroller, cx| {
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
        let Some(entry) = session.read(cx).chat().entries().get(index).cloned() else { return };
        let row = &mut self.rows[index];
        match entry {
            Entry::Agent(message) | Entry::Thought(message) => match &row.text {
                Some(text) => text.update(cx, |text, cx| text.set_text(&message.text, cx)),
                None => row.text = Some(markdown(&message.text, cx)),
            },
            Entry::Tool(tool) => {
                if row.is_open(&tool) && row.content != tool.content {
                    row.bodies = tool.content.iter().map(|content| body(content, cx)).collect();
                    row.content = tool.content;
                }
            }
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
        TextView::new(text).selectable(true).on_link_click(move |url, _, _, cx| {
            // The view is gone only when its window is closing.
            let _ = this.update(cx, |this, cx| this.open_link(url, cx));
        })
    }

    fn render_file_link(&self, id: String, path: &Path, cx: &Context<Self>) -> impl IntoElement {
        let label = path.strip_prefix(self.session.read(cx).cwd()).unwrap_or(path);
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
                let icon = if open { IconName::ChevronDown } else { IconName::ChevronRight };
                header
                    .cursor_pointer()
                    .child(Icon::new(icon).xsmall().text_color(cx.theme().muted_foreground))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(index, !open, cx)))
            })
    }

    fn render_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let (Some(entry), Some(row)) =
            (self.session.read(cx).chat().entries().get(index), self.rows.get(index))
        else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        let content = match entry {
            Entry::User(message) => div()
                .px_3()
                .py_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().secondary)
                .child(message.text.clone())
                .into_any_element(),
            Entry::Agent(_) => {
                div().children(row.text.as_ref().map(|text| self.render_text(text, cx))).into_any_element()
            }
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
                Some(result) => {
                    div().text_sm().text_color(muted).child(result).into_any_element()
                }
                None => self.render_permission(index, permission, cx).into_any_element(),
            },
            Entry::Cancelled => {
                div().text_sm().text_color(muted).child("Stopped").into_any_element()
            }
            Entry::Error(reason) => {
                div().text_sm().text_color(cx.theme().danger).child(reason.clone()).into_any_element()
            }
        };
        div()
            .debug_selector(move || format!("entry-{index}"))
            .w_full()
            .max_w(px(820.))
            .mx_auto()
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
        let title = h_flex()
            .gap_2()
            .min_w_0()
            .child(status_icon(tool.status, cx))
            .child(div().min_w_0().when(!open, |title| title.truncate()).child(tool.title.clone()));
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
                (!tool.content.is_empty()).then_some(open),
                title,
                cx,
            ))
            .child(h_flex().flex_wrap().gap_x_2().children(files.map(|(file, path)| {
                self.render_file_link(format!("file-{index}-{file}"), path, cx)
            })))
            .when(open && !row.bodies.is_empty(), |card| {
                card.child(
                    v_flex()
                        .debug_selector(move || format!("body-{index}"))
                        .gap_2()
                        .children(row.bodies.iter().enumerate().map(|(part, body)| {
                            self.render_body(index, part, body, cx)
                        })),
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
            .child(h_flex().flex_wrap().gap_2().children(permission.options.iter().enumerate().map(
                |(number, option)| {
                    let id = SharedString::from(format!("answer-{index}-{number}"));
                    let selector = id.to_string();
                    let (permission, choice) = (permission.id.clone(), option.id.clone());
                    div().debug_selector(move || selector).child(
                        Button::new(id)
                            .small()
                            .when(option.allows, |button| button.primary())
                            .label(option.name.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session.read(cx).answer(permission.clone(), choice.clone());
                            })),
                    )
                },
            )))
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
            Body::Diff { path, state, lines, hunks } => {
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

    fn render_activity(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let (icon, text) = match self.session.read(cx).chat().state() {
            SessionState::Working => (Spinner::new().xsmall().into_any_element(), "Working…"),
            SessionState::NeedsYou => {
                (Icon::new(IconName::CircleAlert).xsmall().into_any_element(), "Needs your answer")
            }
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
        let render_row = cx.processor(|this, index, _, cx| this.render_row(index, cx));
        v_flex()
            .size_full()
            .child(
                div().flex_1().min_h_0().child(
                    MessageScroller::new("chat", self.scroller.clone(), render_row)
                        .with_row_style(StyleRefinement::default().pb_3()),
                ),
            )
            .children(self.render_activity(cx))
            .child(self.input.clone())
    }
}

impl Row {
    /// An edit shows its diff unless the user closes it.
    fn is_open(&self, tool: &ToolCall) -> bool {
        self.open.unwrap_or_else(|| {
            tool.content.iter().any(|content| matches!(content, ToolContent::Diff { .. }))
        })
    }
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
                Err(error) => {
                    Body::Text(markdown(&format!("Cannot show the diff: {}", error.message()), cx))
                }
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
    let before = if old.is_some() { format!("a/file.{extension}") } else { "/dev/null".into() };
    TextDiff::configure()
        .timeout(DIFF_TIMEOUT)
        .diff_lines(old.unwrap_or_default(), new)
        .unified_diff()
        .missing_newline_hint(false)
        .header(&before, &format!("b/file.{extension}"))
        .to_string()
}

fn status_icon(status: ToolStatus, cx: &App) -> AnyElement {
    let icon = |name, color| Icon::new(name).xsmall().text_color(color).into_any_element();
    match status {
        ToolStatus::Pending | ToolStatus::Running => Spinner::new().xsmall().into_any_element(),
        ToolStatus::Done => icon(IconName::Check, cx.theme().success),
        ToolStatus::Failed => icon(IconName::CircleX, cx.theme().danger),
        ToolStatus::Cancelled => icon(IconName::Minus, cx.theme().muted_foreground),
    }
}

fn render_plan(steps: &[PlanStep], cx: &App) -> impl IntoElement {
    v_flex().gap_1().text_sm().children(steps.iter().map(|step| {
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
    if ["http://", "https://", "mailto:"].iter().any(|scheme| url.starts_with(scheme)) {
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
    use domain::chat::{Message, PermissionOption, TurnEnd, ToolUpdate, Update};
    use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
    use gpui::{ListOffset, Modifiers, TestAppContext, VisualTestContext, size};

    use super::*;
    use crate::adapters::acp::{Command, Event};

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
    ) -> (UnboundedSender<Event>, Entity<ChatView>, Entity<Opened>, &mut VisualTestContext) {
        cx.update(gpui_component::init);
        let (events, receiver) = unbounded();
        let (sender, commands) = unbounded();
        let session = cx.new(|cx| Session::new("/work".into(), sender, receiver, cx));
        let (view, cx) = cx.add_window_view(|window, cx| ChatView::new(session, window, cx));
        let opened = cx.new(|_| Opened { files: Vec::new(), commands, _subscription: None });
        opened.update(cx, |opened, cx| {
            opened._subscription = Some(cx.subscribe(&view, |this: &mut Opened, _, event, _| {
                let ChatEvent::OpenFile(path) = event;
                this.files.push(path.clone());
            }));
        });
        cx.simulate_resize(size(px(900.), px(700.)));
        settle(cx);
        (events, view, opened, cx)
    }

    fn chunk(text: &str) -> Message {
        Message { id: Some("m".into()), text: text.into() }
    }

    #[gpui::test]
    fn shows_a_turn_as_it_arrives(cx: &mut TestAppContext) {
        let (events, view, opened, cx) = open(cx);
        let send = |update, cx: &mut VisualTestContext| {
            events.unbounded_send(Event::Chat(update)).unwrap();
            settle(cx);
        };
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
        assert_eq!(opened.read_with(cx, |opened, _| opened.files.clone()), [Path::new("/work/a.rs")]);
        click(cx, "header-3");
        assert!(cx.debug_bounds("body-3").is_none());
        click(cx, "file-3-0");
        assert_eq!(opened.read_with(cx, |opened, _| opened.files.len()), 2);

        // A new plan replaces the one shown.
        let step = |text: &str| PlanStep { text: text.into(), status: PlanStatus::Running };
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
    fn follows_the_end_until_the_user_scrolls_up(cx: &mut TestAppContext) {
        let (events, view, _, cx) = open(cx);
        let say = |text: &str, cx: &mut VisualTestContext| {
            events.unbounded_send(Event::Chat(Update::AgentChunk(chunk(text)))).unwrap();
            settle(cx);
        };
        let top = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, cx| view.scroller.read(cx).logical_scroll_top())
        };
        events.unbounded_send(Event::Chat(Update::PromptSent("hi".into()))).unwrap();
        say(&"line\n\n".repeat(100), cx);
        let before = top(cx).offset_in_item;
        say(&"line\n\n".repeat(100), cx);
        let after = top(cx).offset_in_item;
        assert!(after > before && before > px(0.), "{before} {after}");

        view.update(cx, |view, cx| {
            view.scroller.update(cx, |scroller, cx| {
                let start = ListOffset { item_ix: 0, offset_in_item: px(0.) };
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
        let option =
            |id: &str, allows| PermissionOption { id: id.into(), name: id.into(), allows };
        let request = |id: &str| Update::PermissionRequested {
            id: id.into(),
            tool: ToolUpdate { id: id.into(), title: Some("make".into()), ..Default::default() },
            options: vec![option("yes", true), option("no", false)],
        };
        let answer = |id: &str, option: &str| Command::Answer { id: id.into(), option: option.into() };
        let sent = |cx: &mut VisualTestContext| {
            opened.update(cx, |opened, _| opened.commands.try_recv().ok())
        };
        send(Update::PromptSent("hi".into()), cx);
        send(request("a"), cx);
        send(request("b"), cx);

        // Two requests at once are answered on their own, in any order.
        click(cx, "answer-4-1");
        assert_eq!(sent(cx), Some(answer("b", "no")));
        send(Update::PermissionAnswered { id: "b".into(), option: "no".into() }, cx);
        assert!(cx.debug_bounds("permission-4").is_none());
        assert!(cx.debug_bounds("permission-2").is_some());

        click(cx, "answer-2-0");
        assert_eq!(sent(cx), Some(answer("a", "yes")));
        assert_eq!(sent(cx), None);

        // Nothing can be answered after the turn ends.
        send(Update::TurnEnded(TurnEnd::Cancelled), cx);
        assert!(cx.debug_bounds("permission-2").is_none());
    }
}
