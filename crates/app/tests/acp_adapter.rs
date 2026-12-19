//! Drives the real Claude Code adapter. It needs a login and uses some quota:
//! `cargo test -p claude-ui --test acp_adapter -- --ignored`

use claude_ui::adapters::acp::{Command, Event, adapter_command, open_session};
use domain::chat::{Chat, Entry, SessionState, Update};
use futures::{StreamExt as _, executor::block_on};

#[test]
#[ignore = "runs real Claude turns"]
fn asks_permission_runs_the_tool_and_stops_a_turn() {
    let folder = tempfile::tempdir().unwrap();
    // Ask even when the user's own settings allow the command.
    std::fs::create_dir(folder.path().join(".claude")).unwrap();
    std::fs::write(
        folder.path().join(".claude/settings.json"),
        r#"{"permissions":{"defaultMode":"default","ask":["Bash"]}}"#,
    )
    .unwrap();

    let adapter = adapter_command(None, std::env::var_os("PATH").as_deref());
    let (commands, mut events, session) = open_session(adapter, folder.path().into());
    let send = move |command| commands.unbounded_send(command).unwrap();

    let drive = async {
        let mut chat = Chat::default();
        let mut usage = None;

        send(Command::Prompt("Use the Bash tool to run exactly: touch made.txt".into()));
        while chat.state() != SessionState::Done {
            match events.next().await.expect("the session goes on") {
                Event::Opened { session_id } => assert!(!session_id.is_empty()),
                Event::Chat(update) => {
                    if let Update::PermissionRequested { id, options, .. } = &update {
                        assert!(!folder.path().join("made.txt").exists());
                        let option = options.iter().find(|option| option.allows).unwrap();
                        send(Command::Answer { id: id.clone(), option: option.id.clone() });
                    }
                    chat.apply(update);
                    assert_ne!(chat.state(), SessionState::Failed, "{:?}", chat.entries());
                }
                Event::Usage(windows) => usage = Some(windows),
                event => panic!("{event:?}"),
            }
        }
        assert!(folder.path().join("made.txt").exists());
        assert!(chat.entries().iter().any(|entry| matches!(entry, Entry::Permission(_))));
        println!("usage: {usage:?}");

        send(Command::Prompt("Without tools, count from 1 to 400, one number per line.".into()));
        let mut stopped = false;
        while chat.entries().last() != Some(&Entry::Cancelled) {
            if let Event::Chat(update) = events.next().await.expect("the session goes on") {
                if matches!(update, Update::AgentChunk(_)) && !stopped {
                    stopped = true;
                    send(Command::Cancel);
                }
                chat.apply(update);
                assert_ne!(chat.state(), SessionState::Done, "the turn ended before the stop");
            }
        }
        assert_eq!(chat.state(), SessionState::Idle);
        // Dropping the command sender ends the session.
        drop(send);
    };
    block_on(async { futures::join!(session, drive) });
}
