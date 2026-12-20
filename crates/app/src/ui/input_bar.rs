//! The message input of a chat: text with `@` mentions, the session's options,
//! and the buttons that send and stop.

use domain::{
    chat::SessionState,
    mention,
    options::{Choice, SessionOption},
};
use gpui::{
    Anchor, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Task, Window, div, prelude::FluentBuilder as _, px, relative,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Enter, Escape, IndentInline, InputEvent, MoveDown, MoveUp, Textarea, TextareaState},
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};

use crate::{
    adapters::files::project_files,
    session::{Phase, Session},
};

const MAX_MATCHES: usize = 8;

pub struct InputBar {
    session: Entity<Session>,
    text: Entity<TextareaState>,
    /// The project's files, as of the last time a mention was started.
    files: Vec<String>,
    load_files: Option<Task<()>>,
    mention: Option<Mention>,
    /// Where the mention starts that the user closed with Escape.
    dismissed: Option<usize>,
    _subscriptions: [Subscription; 2],
}

/// The open list of files.
struct Mention {
    start: usize,
    matches: Vec<String>,
    selected: usize,
}

impl InputBar {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 10)
                .submit_on_enter(true)
                .placeholder("Message Claude, @ to mention a file")
        });
        let subscriptions = [
            cx.subscribe_in(&text, window, |this, _, event, window, cx| match event {
                InputEvent::Change => this.update_mention(cx),
                InputEvent::PressEnter { shift: false, .. } => this.submit(window, cx),
                _ => {}
            }),
            cx.observe(&session, |_, _, cx| cx.notify()),
        ];
        Self {
            session,
            text,
            files: Vec::new(),
            load_files: None,
            mention: None,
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
        let text = self.text.read(cx).value();
        if text.trim().is_empty() || !self.is_usable(cx) {
            return;
        }
        self.session.read(cx).prompt(text.trim().to_owned());
        self.text
            .update(cx, |text, cx| text.set_value("", window, cx));
        self.mention = None;
        cx.notify();
    }

    fn update_mention(&mut self, cx: &mut Context<Self>) {
        let state = self.text.read(cx);
        let (text, cursor) = (state.value(), state.cursor());
        let found = mention::at_cursor(&text, cursor);
        if found.is_none() {
            self.dismissed = None;
        }
        let found = found.filter(|(range, _)| self.dismissed != Some(range.start));
        let was_open = self.mention.is_some();
        self.mention = found.map(|(range, query)| Mention {
            start: range.start,
            matches: mention::search(&self.files, query, MAX_MATCHES),
            selected: 0,
        });
        if self.mention.is_some() && !was_open {
            self.reload_files(cx);
        }
        cx.notify();
    }

    fn reload_files(&mut self, cx: &mut Context<Self>) {
        let folder = self.session.read(cx).cwd().to_owned();
        let files = cx.background_spawn(async move { project_files(&folder) });
        self.load_files = Some(cx.spawn(async move |this, cx| {
            let files = files.await;
            // The view is gone only when its window is closing.
            let _ = this.update(cx, |this, cx| {
                this.files = files;
                if this.mention.is_some() {
                    this.update_mention(cx);
                }
            });
        }));
    }

    /// Moves the selection, and returns whether there is a list to move in.
    fn select(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let Some(mention) = self
            .mention
            .as_mut()
            .filter(|mention| !mention.matches.is_empty())
        else {
            return false;
        };
        let count = mention.matches.len();
        mention.selected = (mention.selected + if down { 1 } else { count - 1 }) % count;
        cx.notify();
        true
    }

    /// Puts the selected file in the text, and returns whether there was one.
    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(mention) = self.mention.take() else {
            return false;
        };
        cx.notify();
        let Some(path) = mention.matches.get(mention.selected) else {
            return false;
        };
        // The cursor can have moved since the list opened.
        let state = self.text.read(cx);
        let value = state.value();
        let Some((range, _)) = mention::at_cursor(&value, state.cursor())
            .filter(|(range, _)| range.start == mention.start)
        else {
            return false;
        };
        self.text.update(cx, |text, cx| {
            text.set_selections(vec![(range, false)], cx);
            text.replace(mention::text(path), window, cx);
        });
        true
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        self.dismissed = self.mention.take().map(|mention| mention.start);
        cx.notify();
        self.dismissed.is_some()
    }

    fn render_matches(&self, mention: &Mention, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .debug_selector(|| "mentions".into())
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
            .children(mention.matches.iter().enumerate().map(|(index, path)| {
                div()
                    .id(("mention", index))
                    .debug_selector(move || format!("mention-{index}"))
                    .px_2()
                    .py_1()
                    .truncate()
                    .cursor_pointer()
                    .when(index == mention.selected, |row| row.bg(cx.theme().accent))
                    .child(path.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(mention) = &mut this.mention {
                            mention.selected = index;
                        }
                        this.accept(window, cx);
                        this.focus(window, cx);
                    }))
            }))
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
        let empty = self.text.read(cx).value().trim().is_empty();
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
                    .child(div().min_w_0().truncate().child(message.text.clone()))
            }))
            .child(Textarea::new(&self.text).appearance(false))
            .child(
                h_flex()
                    .gap_1()
                    .children(
                        session
                            .options()
                            .iter()
                            .map(|option| self.render_option(option, cx)),
                    )
                    .child(div().flex_1())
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
                self.mention
                    .as_ref()
                    .filter(|mention| !mention.matches.is_empty()),
                |bar, mention| bar.child(self.render_matches(mention, cx)),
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
    use crate::adapters::acp::{Command, Event};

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
        assert!(sent.ends_with("@alp"), "{sent}");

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
            text: "more".into(),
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
}
