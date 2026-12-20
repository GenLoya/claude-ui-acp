//! Drives the real Claude Code adapter. It needs a login and uses some quota:
//! `cargo test -p claude-ui --test acp_adapter -- --ignored`

use claude_ui::adapters::acp::{Command, Event, Start, adapter_command, open_session};
use domain::{
    chat::{Chat, Entry, SessionState, Update},
    options::{OptionKind, SessionOption},
};
use futures::{StreamExt as _, channel::mpsc::UnboundedReceiver, executor::block_on};

/// The session's events, with what they add up to.
struct Watched {
    events: UnboundedReceiver<Event>,
    chat: Chat,
    options: Vec<SessionOption>,
}

impl Watched {
    async fn next(&mut self) -> Event {
        let event = self.events.next().await.expect("the session goes on");
        match &event {
            Event::Chat(update) => {
                self.chat.apply(update.clone());
                assert_ne!(
                    self.chat.state(),
                    SessionState::Failed,
                    "{:?}",
                    self.chat.entries()
                );
            }
            Event::Options(options) => self.options = options.clone(),
            Event::LoginRequired | Event::Notice(_) | Event::Failed(_) => panic!("{event:?}"),
            Event::Features(_)
            | Event::Opened { .. }
            | Event::Title(_)
            | Event::Usage(_)
            | Event::Mode(_)
            | Event::Commands(_)
            | Event::Context(_)
            | Event::AgentNotice(_) => {}
        }
        event
    }

    fn current(&self, kind: OptionKind) -> Option<&str> {
        let option = self.options.iter().find(|option| option.kind == kind)?;
        Some(&option.current)
    }
}

#[test]
#[ignore = "runs real Claude turns"]
fn switches_the_model_asks_permission_steers_and_stops() {
    let folder = tempfile::tempdir().unwrap();
    // Ask even when the user's own settings allow the command.
    std::fs::create_dir(folder.path().join(".claude")).unwrap();
    std::fs::write(
        folder.path().join(".claude/settings.json"),
        r#"{"permissions":{"defaultMode":"default","ask":["Bash"]}}"#,
    )
    .unwrap();
    let made = folder.path().join("made.txt");

    let adapter = adapter_command(None, std::env::var_os("PATH").as_deref());
    let (commands, events, session) = open_session(
        adapter,
        folder.path().into(),
        Start::New {
            role: None,
            model: None,
        },
    );
    let send = move |command| commands.unbounded_send(command).unwrap();

    let drive = async {
        let mut session = Watched {
            events,
            chat: Chat::default(),
            options: Vec::new(),
        };

        for (kind, value) in [(OptionKind::Model, "haiku"), (OptionKind::Mode, "default")] {
            while session.current(kind).is_none() {
                session.next().await;
            }
            let option = session
                .options
                .iter()
                .find(|option| option.kind == kind)
                .unwrap();
            send(Command::SetOption {
                option: option.id.clone(),
                value: value.into(),
            });
            while session.current(kind) != Some(value) {
                session.next().await;
            }
        }

        send(Command::Prompt(
            "Use the Bash tool to run exactly: sleep 3 && touch made.txt".into(),
        ));
        let mut steered = false;
        while session.chat.state() != SessionState::Done {
            match session.next().await {
                Event::Chat(Update::PermissionRequested { id, options, .. }) => {
                    assert!(!made.exists());
                    let option = options.iter().find(|option| option.allows).unwrap();
                    send(Command::Answer {
                        id,
                        option: option.id.clone(),
                    });
                }
                // The command runs now, so this message joins its turn.
                Event::Chat(Update::PermissionAnswered { .. }) if !steered => {
                    steered = true;
                    send(Command::Prompt(
                        "Also end your reply with the word PINEAPPLE.".into(),
                    ));
                }
                _ => {}
            }
        }
        assert!(made.exists());
        assert!(session.chat.queued().is_empty());
        let messages = session
            .chat
            .entries()
            .iter()
            .filter(|e| matches!(e, Entry::User(_)));
        assert_eq!(messages.count(), 2);
        let answered = session.chat.entries().iter().any(
            |entry| matches!(entry, Entry::Agent(message) if message.text.contains("PINEAPPLE")),
        );
        assert!(answered, "{:?}", session.chat.entries());

        send(Command::Prompt(
            "Without tools, count from 1 to 400, one number per line.".into(),
        ));
        let mut stopped = false;
        while session.chat.entries().last() != Some(&Entry::Cancelled) {
            if matches!(session.next().await, Event::Chat(Update::AgentChunk(_))) && !stopped {
                stopped = true;
                send(Command::Cancel);
            }
            assert!(
                !stopped || session.chat.state() != SessionState::Done,
                "it ended by itself"
            );
        }
        assert_eq!(session.chat.state(), SessionState::Idle);
        // Dropping the command sender ends the session.
        drop(send);
    };
    block_on(async { futures::join!(session, drive) });
}
