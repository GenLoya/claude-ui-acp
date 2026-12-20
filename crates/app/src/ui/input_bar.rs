//! The message input of a chat: text with `@` mentions, the session's options,
//! and the buttons that send and stop.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use domain::{
    chat::{Message, SessionState},
    command::{self, SlashCommand},
    image::{Image, ImageError, ImageFormat},
    mention,
    options::{Choice, SessionOption},
};
use gpui::{
    Anchor, AppContext as _, ClipboardEntry, ClipboardItem, Context, Entity,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, PathPromptOptions, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription,
    Task, Window, div, img, prelude::FluentBuilder as _, px, relative,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Enter, Escape, IndentInline, InputEvent, MoveDown, MoveUp, Textarea, TextareaState},
    menu::{DropdownMenu as _, PopupMenuItem},
    progress::ProgressCircle,
    tooltip::Tooltip,
    v_flex,
};

use crate::{
    adapters::files::{Attachment, attachment, project_files},
    session::{Phase, Session},
};

const MAX_MATCHES: usize = 8;

pub struct InputBar {
    session: Entity<Session>,
    text: Entity<TextareaState>,
    /// The project's files, as of the last time a mention was started.
    files: Vec<String>,
    load_files: Option<Task<()>>,
    list: Option<List>,
    /// The commands that `list` was made from.
    commands: Vec<SlashCommand>,
    /// The images that go with the message.
    images: Vec<(Image, Arc<gpui::Image>)>,
    /// Why something was not attached.
    problem: Option<SharedString>,
    /// Where the mention or command starts whose list the user closed with Escape.
    dismissed: Option<usize>,
    _subscriptions: [Subscription; 2],
}

/// The open list of files or commands.
struct List {
    start: usize,
    items: Items,
    selected: usize,
}

enum Items {
    Files(Vec<String>),
    Commands(Vec<SlashCommand>),
}

impl List {
    fn len(&self) -> usize {
        match &self.items {
            Items::Files(files) => files.len(),
            Items::Commands(commands) => commands.len(),
        }
    }

    /// The text that the selected item puts in the message.
    fn text(&self) -> Option<String> {
        match &self.items {
            Items::Files(files) => files.get(self.selected).map(|path| mention::text(path)),
            Items::Commands(commands) => commands.get(self.selected).map(command::text),
        }
    }
}

/// An image as the window draws it.
pub fn picture(image: &Image) -> Arc<gpui::Image> {
    let format = match image.format {
        ImageFormat::Png => gpui::ImageFormat::Png,
        ImageFormat::Jpeg => gpui::ImageFormat::Jpeg,
        ImageFormat::Gif => gpui::ImageFormat::Gif,
        ImageFormat::Webp => gpui::ImageFormat::Webp,
    };
    Arc::new(gpui::Image::from_bytes(format, image.data.to_vec()))
}

impl InputBar {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 10)
                .submit_on_enter(true)
                .placeholder("Message Claude, @ for files, / for commands")
        });
        let subscriptions = [
            cx.subscribe_in(&text, window, |this, _, event, window, cx| match event {
                InputEvent::Change => this.update_list(cx),
                InputEvent::PressEnter { shift: false, .. } => this.submit(window, cx),
                _ => {}
            }),
            cx.observe(&session, |this, session, cx| {
                let is_commands = matches!(
                    &this.list,
                    Some(List {
                        items: Items::Commands(_),
                        ..
                    })
                );
                let typed = this.text.read(cx).value().starts_with('/');
                if (is_commands || typed) && session.read(cx).slash_commands() != this.commands {
                    this.update_list(cx);
                }
                cx.notify();
            }),
        ];
        Self {
            session,
            text,
            files: Vec::new(),
            load_files: None,
            list: None,
            commands: Vec::new(),
            images: Vec::new(),
            problem: None,
            dismissed: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |text, cx| text.focus(window, cx));
    }

    /// A message to a broken session would be lost.
    fn is_usable(&self, cx: &Context<Self>) -> bool {
        matches!(self.session.read(cx).phase(), Phase::Opening | Phase::Open)
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_message(cx) || !self.is_usable(cx) {
            return;
        }
        let text = self.text.read(cx).value().trim().to_owned();
        let images = self.images.drain(..).map(|(image, _)| image).collect();
        self.session.read(cx).prompt(Message {
            id: None,
            text,
            images,
        });
        self.text
            .update(cx, |text, cx| text.set_value("", window, cx));
        self.list = None;
        self.problem = None;
        cx.notify();
    }

    fn has_message(&self, cx: &Context<Self>) -> bool {
        !self.images.is_empty() || !self.text.read(cx).value().trim().is_empty()
    }

    fn update_list(&mut self, cx: &mut Context<Self>) {
        let state = self.text.read(cx);
        let (text, cursor) = (state.value(), state.cursor());
        let had_files = matches!(
            &self.list,
            Some(List {
                items: Items::Files(_),
                ..
            })
        );
        let commands = command::at_cursor(&text, cursor).map(|(range, query)| {
            self.commands = self.session.read(cx).slash_commands().to_vec();
            let found = command::search(&self.commands, query, MAX_MATCHES);
            (range.start, Items::Commands(found))
        });
        let found = commands.or_else(|| {
            let (range, query) = mention::at_cursor(&text, cursor)?;
            let found = mention::search(&self.files, query, MAX_MATCHES);
            Some((range.start, Items::Files(found)))
        });
        if found.is_none() {
            self.dismissed = None;
        }
        let found = found.filter(|(start, _)| self.dismissed != Some(*start));
        self.list = found.map(|(start, items)| List {
            start,
            items,
            selected: 0,
        });
        if !had_files
            && matches!(
                &self.list,
                Some(List {
                    items: Items::Files(_),
                    ..
                })
            )
        {
            self.reload_files(cx);
        }
        cx.notify();
    }

    /// Attaches an image, or says why it cannot.
    fn add_image(&mut self, image: Result<Image, ImageError>, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let accepts = session.features().images || *session.phase() == Phase::Opening;
        match image {
            Ok(_) if !accepts => {
                self.problem = Some("This version of Claude Code takes no images".into());
            }
            Ok(image) => {
                let picture = picture(&image);
                self.images.push((image, picture));
                self.problem = None;
            }
            Err(error) => self.problem = Some(error.to_string().into()),
        }
        cx.notify();
    }

    /// Attaches the images among `paths`, and mentions the other files.
    pub fn add_files(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let read = cx.background_spawn(async move {
            paths
                .iter()
                .map(|path| attachment(path))
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let attachments = read.await;
            // The view is gone only when its window is closing.
            let _ = this.update_in(cx, |this, window, cx| {
                let mut problem = None;
                for attachment in attachments {
                    match attachment {
                        Attachment::Image(image) => this.add_image(Ok(image), cx),
                        Attachment::Mention(path) => this.mention(&path, window, cx),
                        Attachment::Refused(reason) => problem = Some(reason.into()),
                    }
                }
                this.problem = problem.or(this.problem.take());
                this.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn mention(&self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let cwd = self.session.read(cx).cwd();
        let path = path.strip_prefix(cwd).unwrap_or(path).display().to_string();
        let path = if cfg!(windows) {
            path.replace('\\', "/")
        } else {
            path
        };
        let value = self.text.read(cx).value();
        let before = value[..self.text.read(cx).cursor()].chars().next_back();
        let space = before.is_some_and(|before| !before.is_whitespace());
        let text = format!("{}{}", if space { " " } else { "" }, mention::text(&path));
        self.text
            .update(cx, |input, cx| input.insert(text, window, cx));
    }

    /// Takes what the text input cannot. Returns whether there was any.
    fn paste(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut taken = false;
        for entry in &item.entries {
            match entry {
                ClipboardEntry::Image(image) => {
                    self.add_image(Image::new(image.bytes.clone()), cx);
                    taken = true;
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    self.add_files(paths.paths().to_vec(), window, cx);
                    taken = true;
                }
                ClipboardEntry::String(_) => {}
            }
        }
        taken
    }

    fn pick_files(&self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = paths.await;
            // The view is gone only when its window is closing.
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok(Some(paths))) => this.add_files(paths, window, cx),
                Ok(Err(error)) => {
                    this.problem = Some(format!("Cannot open the file picker: {error}").into());
                    cx.notify();
                }
                Ok(Ok(None)) | Err(_) => {}
            });
        })
        .detach();
    }

    fn reload_files(&mut self, cx: &mut Context<Self>) {
        let folder = self.session.read(cx).cwd().to_owned();
        let files = cx.background_spawn(async move { project_files(&folder) });
        self.load_files = Some(cx.spawn(async move |this, cx| {
            let files = files.await;
            // The view is gone only when its window is closing.
            let _ = this.update(cx, |this, cx| {
                this.files = files;
                if matches!(
                    &this.list,
                    Some(List {
                        items: Items::Files(_),
                        ..
                    })
                ) {
                    this.update_list(cx);
                }
            });
        }));
    }

    /// Moves the selection, and returns whether there is a list to move in.
    fn select(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let Some(list) = self.list.as_mut().filter(|list| list.len() > 0) else {
            return false;
        };
        let count = list.len();
        list.selected = (list.selected + if down { 1 } else { count - 1 }) % count;
        cx.notify();
        true
    }

    /// Puts the selected item in the text, and returns whether there was one.
    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(list) = self.list.take() else {
            return false;
        };
        cx.notify();
        let Some(new) = list.text() else {
            return false;
        };
        // The cursor can have moved since the list opened.
        let state = self.text.read(cx);
        let (value, cursor) = (state.value(), state.cursor());
        let found = match list.items {
            Items::Files(_) => mention::at_cursor(&value, cursor),
            Items::Commands(_) => command::at_cursor(&value, cursor),
        };
        let Some((range, _)) = found.filter(|(range, _)| range.start == list.start) else {
            return false;
        };
        self.text.update(cx, |text, cx| {
            text.set_selections(vec![(range, false)], cx);
            text.replace(new, window, cx);
        });
        true
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        self.dismissed = self.list.take().map(|list| list.start);
        cx.notify();
        self.dismissed.is_some()
    }

    fn render_list(&self, list: &List, cx: &Context<Self>) -> impl IntoElement {
        let (name, item) = match list.items {
            Items::Files(_) => ("mentions", "mention"),
            Items::Commands(_) => ("commands", "command"),
        };
        let rows: Vec<(String, Option<String>)> = match &list.items {
            Items::Files(files) => files.iter().map(|path| (path.clone(), None)).collect(),
            Items::Commands(commands) => commands
                .iter()
                .map(|command| {
                    let description = command.description.lines().next();
                    (format!("/{}", command.name), description.map(Into::into))
                })
                .collect(),
        };
        v_flex()
            .debug_selector(move || name.into())
            .occlude()
            .absolute()
            .bottom(relative(1.))
            .left_0()
            .w_full()
            .mb_1()
            .p_1()
            .text_sm()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .children(rows.into_iter().enumerate().map(|(index, (text, detail))| {
                h_flex()
                    .id((item, index))
                    .debug_selector(move || format!("{item}-{index}"))
                    .gap_3()
                    .px_2()
                    .py_1()
                    .cursor_pointer()
                    .when(index == list.selected, |row| row.bg(cx.theme().accent))
                    .child(div().min_w_0().truncate().child(text))
                    .children(detail.map(|detail| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(detail)
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(list) = &mut this.list {
                            list.selected = index;
                        }
                        this.accept(window, cx);
                        this.focus(window, cx);
                    }))
            }))
    }

    fn render_images(&self, cx: &Context<Self>) -> impl IntoElement {
        h_flex()
            .flex_wrap()
            .gap_2()
            .children(self.images.iter().enumerate().map(|(index, (_, picture))| {
                div()
                    .debug_selector(move || format!("image-{index}"))
                    .relative()
                    .size(px(64.))
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(
                        img(picture.clone())
                            .size_full()
                            .object_fit(ObjectFit::Contain),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .rounded(cx.theme().radius)
                            .bg(cx.theme().background)
                            .debug_selector(move || format!("remove-image-{index}"))
                            .child(
                                Button::new(("remove-image", index))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Close)
                                    .tooltip("Remove")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.images.remove(index);
                                        cx.notify();
                                    })),
                            ),
                    )
            }))
    }

    fn render_context(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let context = self.session.read(cx).context()?;
        let percent = context.percent()?.min(100.);
        let theme = cx.theme();
        let (name, color) = if context.is_nearly_full() {
            ("context-warning", theme.warning)
        } else {
            ("context", theme.muted_foreground)
        };
        let (used, size) = (grouped(context.used), grouped(context.size));
        let tooltip = format!("{used} of {size} tokens of the context window are in use");
        Some(
            h_flex()
                .id("context")
                .debug_selector(move || format!("{name}-{percent:.0}"))
                .gap_1()
                .px_1()
                .text_xs()
                .text_color(color)
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .child(
                    ProgressCircle::new("context-circle")
                        .xsmall()
                        .color(color)
                        .value(percent as f32),
                )
                .child(format!("{percent:.0}%")),
        )
    }

    fn render_option(&self, option: &SessionOption, cx: &Context<Self>) -> impl IntoElement {
        let id = SharedString::from(format!("option-{}", option.id));
        let selector = id.to_string();
        let session = self.session.clone();
        let label = option.current_name().to_owned();
        let tooltip = option.name.clone();
        let option = option.clone();
        div().debug_selector(move || selector).child(
            Button::new(id)
                .ghost()
                .xsmall()
                .text_color(cx.theme().muted_foreground)
                .label(label)
                .tooltip(tooltip)
                .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                    option.choices.iter().fold(
                        menu.max_h(px(400.)).scrollable(true),
                        |menu, choice| {
                            let (session, option_id, value) =
                                (session.clone(), option.id.clone(), choice.id.clone());
                            menu.item(
                                PopupMenuItem::new(choice_label(choice))
                                    .checked(choice.id == option.current)
                                    .on_click(move |_, _, cx| {
                                        session
                                            .read(cx)
                                            .set_option(option_id.clone(), value.clone());
                                    }),
                            )
                        },
                    )
                }),
        )
    }
}

/// A number with its thousands apart, such as `200,000`.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

fn choice_label(choice: &Choice) -> String {
    match &choice.description {
        Some(description) => format!("{} · {description}", choice.name),
        None => choice.name.clone(),
    }
}

impl Render for InputBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let running = matches!(
            session.chat().state(),
            SessionState::Working | SessionState::NeedsYou
        );
        let empty = !self.has_message(cx);
        let hint = command::hint(session.slash_commands(), &self.text.read(cx).value())
            .map(|hint| hint.to_owned());
        let this = cx.weak_entity();
        let send_tooltip = if running {
            "Send during this turn"
        } else {
            "Send"
        };

        v_flex()
            .relative()
            .debug_selector(|| "input-bar".into())
            .m_3()
            .p_2()
            .gap_1()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            // While the list of files is open, it gets these keys before the text.
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                if this.select(false, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                if this.select(true, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
                if !enter.shift && !enter.secondary && this.accept(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.accept(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                if this.dismiss(cx) {
                    cx.stop_propagation();
                }
            }))
            .children(session.chat().queued().iter().map(|message| {
                h_flex()
                    .debug_selector(|| "queued".into())
                    .gap_2()
                    .px_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Queued")
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(message.message.text.clone()),
                    )
                    .children(
                        (!message.message.images.is_empty())
                            .then(|| Icon::new(gpui_kit_assets::IconName::Paperclip).xsmall()),
                    )
            }))
            .when(!self.images.is_empty(), |bar| {
                bar.child(self.render_images(cx))
            })
            .children(self.problem.clone().map(|problem| {
                div()
                    .debug_selector(|| "attach-problem".into())
                    .px_2()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(problem)
            }))
            .child(
                Textarea::new(&self.text)
                    .appearance(false)
                    .on_paste(move |item, window, cx| {
                        this.update(cx, |this, cx| this.paste(item, window, cx))
                            .unwrap_or(false)
                    }),
            )
            .children(hint.map(|hint| {
                div()
                    .debug_selector(|| "command-hint".into())
                    .px_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(hint)
            }))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        div().debug_selector(|| "attach".into()).child(
                            Button::new("attach")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(gpui_kit_assets::IconName::Paperclip))
                                .tooltip("Attach images or mention files")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pick_files(window, cx);
                                })),
                        ),
                    )
                    .children(
                        session
                            .options()
                            .iter()
                            .map(|option| self.render_option(option, cx)),
                    )
                    .child(div().flex_1())
                    .children(self.render_context(cx))
                    .when(running, |bar| {
                        bar.child(
                            div().debug_selector(|| "stop".into()).child(
                                Button::new("stop")
                                    .small()
                                    .icon(IconName::Square)
                                    .tooltip("Stop this turn")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.session.read(cx).stop();
                                    })),
                            ),
                        )
                    })
                    .child(
                        div().debug_selector(|| "send".into()).child(
                            Button::new("send")
                                .primary()
                                .small()
                                .icon(IconName::ArrowUp)
                                .tooltip(send_tooltip)
                                .disabled(empty || !self.is_usable(cx))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit(window, cx);
                                })),
                        ),
                    ),
            )
            .when_some(
                self.list.as_ref().filter(|list| list.len() > 0),
                |bar, list| bar.child(self.render_list(list, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        chat::{TurnEnd, Update},
        options::OptionKind,
    };
    use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
    use gpui::{Modifiers, TestAppContext, VisualTestContext, size};

    use super::*;
    use crate::adapters::acp::{Command, Event, Features};
    use domain::usage::ContextUse;

    struct Harness {
        bar: Entity<InputBar>,
        events: UnboundedSender<Event>,
        commands: UnboundedReceiver<Command>,
        folder: tempfile::TempDir,
    }

    /// The bar at the bottom of a window, as in a chat.
    struct BottomBar(Entity<InputBar>);

    impl Render for BottomBar {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .size_full()
                .child(div().flex_1())
                .child(self.0.clone())
        }
    }

    fn open(cx: &mut TestAppContext) -> (Harness, &mut VisualTestContext) {
        cx.update(gpui_component::init);
        // Files are listed on a real disk.
        cx.executor().allow_parking();
        let folder = tempfile::tempdir().unwrap();
        for file in ["alpha.rs", "beta.rs", "be ta.md"] {
            std::fs::write(folder.path().join(file), "").unwrap();
        }
        let (events, receiver) = unbounded();
        let (sender, commands) = unbounded();
        let cwd = folder.path().to_owned();
        let session = cx.new(|cx| Session::new(cwd, sender, receiver, cx));
        let (window, cx) = cx.add_window_view(|window, cx| {
            BottomBar(cx.new(|cx| InputBar::new(session, window, cx)))
        });
        let bar = window.read_with(cx, |window, _| window.0.clone());
        cx.simulate_resize(size(px(800.), px(700.)));
        cx.update(|window, cx| bar.update(cx, |bar, cx| bar.focus(window, cx)));
        settle(cx);
        (
            Harness {
                bar,
                events,
                commands,
                folder,
            },
            cx,
        )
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

    impl Harness {
        fn keys(&self, keys: &str, cx: &mut VisualTestContext) {
            cx.simulate_keystrokes(keys);
            settle(cx);
        }

        fn send(&self, event: Event, cx: &mut VisualTestContext) {
            self.events.unbounded_send(event).unwrap();
            settle(cx);
        }

        fn text(&self, cx: &mut VisualTestContext) -> String {
            self.bar
                .read_with(cx, |bar, cx| bar.text.read(cx).value().to_string())
        }

        fn command(&mut self) -> Option<Command> {
            self.commands.try_recv().ok()
        }
    }

    #[gpui::test]
    fn enter_sends_and_shift_enter_adds_a_line(cx: &mut TestAppContext) {
        let (mut harness, cx) = open(cx);
        harness.keys("enter", cx);
        assert_eq!(harness.command(), None);

        cx.simulate_input("one");
        harness.keys("shift-enter", cx);
        cx.simulate_input("two");
        harness.keys("enter", cx);
        assert_eq!(harness.command(), Some(Command::Prompt("one\ntwo".into())));
        assert_eq!(harness.text(cx), "");

        cx.simulate_input("three");
        settle(cx);
        click(cx, "send");
        assert_eq!(harness.command(), Some(Command::Prompt("three".into())));
    }

    #[gpui::test]
    fn mentions_a_file(cx: &mut TestAppContext) {
        let (mut harness, cx) = open(cx);
        cx.simulate_input("see @be");
        settle(cx);
        // "beta.rs" and "be ta.md", shortest first.
        assert!(cx.debug_bounds("mention-1").is_some());
        assert!(cx.debug_bounds("mention-2").is_none());
        harness.keys("enter", cx);
        assert_eq!(harness.text(cx), "see @beta.rs ");
        assert!(cx.debug_bounds("mentions").is_none());

        cx.simulate_input("@be");
        settle(cx);
        harness.keys("down", cx);
        harness.keys("tab", cx);
        assert_eq!(harness.text(cx), "see @beta.rs @\"be ta.md\" ");

        cx.simulate_input("@al");
        settle(cx);
        click(cx, "mention-0");
        assert!(harness.text(cx).ends_with("@alpha.rs "));

        // After Escape, Enter sends the text as it is.
        cx.simulate_input("@al");
        settle(cx);
        harness.keys("escape", cx);
        cx.simulate_input("p");
        settle(cx);
        assert!(cx.debug_bounds("mentions").is_none());
        harness.keys("enter", cx);
        let Some(Command::Prompt(sent)) = harness.command() else {
            panic!("nothing sent")
        };
        assert!(sent.text.ends_with("@alp"), "{sent:?}");

        // A new file is offered the next time.
        std::fs::write(harness.folder.path().join("gamma.rs"), "").unwrap();
        cx.simulate_input("@gam");
        settle(cx);
        assert!(cx.debug_bounds("mention-0").is_some());
    }

    #[gpui::test]
    fn stops_a_turn_and_shows_what_waits(cx: &mut TestAppContext) {
        let (mut harness, cx) = open(cx);
        assert!(cx.debug_bounds("stop").is_none());
        harness.send(Event::Chat(Update::PromptSent("hi".into())), cx);
        click(cx, "stop");
        assert_eq!(harness.command(), Some(Command::Cancel));

        let queued = Update::Queued {
            id: "q".into(),
            message: "more".into(),
        };
        harness.send(Event::Chat(queued), cx);
        assert!(cx.debug_bounds("queued").is_some());
        harness.send(Event::Chat(Update::QueuedAccepted { id: "q".into() }), cx);
        assert!(cx.debug_bounds("queued").is_none());

        harness.send(Event::Chat(Update::TurnEnded(TurnEnd::Cancelled)), cx);
        assert!(cx.debug_bounds("stop").is_none());
    }

    #[gpui::test]
    fn picks_a_model(cx: &mut TestAppContext) {
        let (mut harness, cx) = open(cx);
        let choice = |id: &str| Choice {
            id: id.into(),
            name: id.to_uppercase(),
            description: None,
        };
        let model = SessionOption {
            id: "model".into(),
            name: "Model".into(),
            kind: OptionKind::Model,
            current: "opus".into(),
            choices: vec![choice("opus"), choice("haiku")],
        };
        harness.send(Event::Options(vec![model]), cx);
        click(cx, "option-model");
        harness.keys("down", cx);
        harness.keys("down", cx);
        harness.keys("enter", cx);
        let picked = Command::SetOption {
            option: "model".into(),
            value: "haiku".into(),
        };
        assert_eq!(harness.command(), Some(picked));
    }

    fn command(name: &str, hint: Option<&str>) -> SlashCommand {
        SlashCommand {
            name: name.into(),
            description: format!("Does {name}"),
            hint: hint.map(Into::into),
        }
    }

    #[gpui::test]
    fn picks_a_slash_command(cx: &mut TestAppContext) {
        let (mut harness, cx) = open(cx);
        // The list opens even if the commands arrive after the slash.
        cx.simulate_input("/comp");
        settle(cx);
        assert!(cx.debug_bounds("commands").is_none());
        let commands = vec![command("clear", None), command("compact", Some("how"))];
        harness.send(Event::Commands(commands), cx);
        assert!(cx.debug_bounds("command-0").is_some());
        assert!(cx.debug_bounds("command-1").is_none());

        harness.keys("enter", cx);
        assert_eq!(harness.text(cx), "/compact ");
        assert_eq!(harness.command(), None, "nothing is sent yet");
        assert!(cx.debug_bounds("command-hint").is_some());
        cx.simulate_input("x");
        settle(cx);
        assert!(cx.debug_bounds("command-hint").is_none());
        harness.keys("enter", cx);
        assert_eq!(
            harness.command(),
            Some(Command::Prompt("/compact x".into()))
        );

        cx.simulate_input("/");
        settle(cx);
        harness.keys("down", cx);
        harness.keys("tab", cx);
        assert_eq!(harness.text(cx), "/compact ");
        harness.keys("enter", cx);
        harness.command();

        // A slash after other text is no command, and Escape closes the list.
        cx.simulate_input("see /");
        settle(cx);
        assert!(cx.debug_bounds("commands").is_none());
        harness.keys("enter", cx);
        cx.simulate_input("/");
        settle(cx);
        harness.keys("escape", cx);
        assert!(cx.debug_bounds("commands").is_none());
    }

    const GIF: &[u8] = b"GIF89a";

    fn paste(harness: &Harness, entry: ClipboardEntry, cx: &mut VisualTestContext) {
        cx.write_to_clipboard(ClipboardItem {
            entries: vec![entry],
        });
        harness.keys(
            if cfg!(target_os = "macos") {
                "cmd-v"
            } else {
                "ctrl-v"
            },
            cx,
        );
    }

    #[gpui::test]
    fn sends_pasted_images_also_without_text(cx: &mut TestAppContext) {
        let (mut harness, cx) = open(cx);
        harness.send(
            Event::Features(Features {
                images: true,
                ..Features::default()
            }),
            cx,
        );
        harness.send(
            Event::Opened {
                session_id: "s".into(),
            },
            cx,
        );
        let image = |format, bytes: &[u8]| {
            ClipboardEntry::Image(gpui::Image::from_bytes(format, bytes.to_vec()))
        };
        paste(&harness, image(gpui::ImageFormat::Gif, GIF), cx);
        paste(&harness, image(gpui::ImageFormat::Gif, GIF), cx);
        assert!(cx.debug_bounds("image-1").is_some());
        click(cx, "remove-image-1");
        assert!(cx.debug_bounds("image-1").is_none());

        paste(&harness, image(gpui::ImageFormat::Bmp, b"BM"), cx);
        assert!(cx.debug_bounds("attach-problem").is_some());
        assert!(cx.debug_bounds("image-1").is_none());

        click(cx, "send");
        let image = Image::new(GIF.to_vec()).unwrap();
        let message = Message {
            images: vec![image],
            ..Message::default()
        };
        assert_eq!(harness.command(), Some(Command::Prompt(message)));
        assert!(cx.debug_bounds("image-0").is_none());
        assert!(cx.debug_bounds("attach-problem").is_none());
    }

    #[gpui::test]
    fn attaches_dropped_images_and_mentions_other_files(cx: &mut TestAppContext) {
        let (harness, cx) = open(cx);
        let picture = harness.folder.path().join("a.gif");
        std::fs::write(&picture, GIF).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let other = outside.path().join("notes.txt");
        std::fs::write(&other, "").unwrap();
        let paths = vec![
            picture,
            harness.folder.path().join("be ta.md"),
            other.clone(),
        ];
        cx.simulate_input("see");
        cx.update(|window, cx| {
            harness
                .bar
                .update(cx, |bar, cx| bar.add_files(paths.clone(), window, cx));
        });
        settle(cx);
        assert!(cx.debug_bounds("image-0").is_some());
        let expected = format!("see @\"be ta.md\" @{} ", other.display());
        assert_eq!(harness.text(cx), expected);

        // An agent that takes no images gets none.
        harness.send(
            Event::Opened {
                session_id: "s".into(),
            },
            cx,
        );
        cx.update(|window, cx| {
            let paths = paths[..1].to_vec();
            harness
                .bar
                .update(cx, |bar, cx| bar.add_files(paths, window, cx));
        });
        settle(cx);
        assert!(cx.debug_bounds("attach-problem").is_some());
        assert!(cx.debug_bounds("image-1").is_none());
    }

    #[gpui::test]
    fn shows_how_full_the_context_is(cx: &mut TestAppContext) {
        let (harness, cx) = open(cx);
        let context = |used| {
            Event::Context(ContextUse {
                used,
                size: 200_000,
            })
        };
        harness.send(context(50_000), cx);
        assert!(cx.debug_bounds("context-25").is_some());
        harness.send(context(170_000), cx);
        assert!(cx.debug_bounds("context-warning-85").is_some());
        assert_eq!(
            [grouped(7), grouped(1_000), grouped(200_000)],
            ["7", "1,000", "200,000"]
        );
    }
}
