//! Shows a real turn in the app's window, and allows every permission once:
//! `cargo run -p claude-ui --example chat_view -- <session-folder> <prompt>`
//!
//! It saves no app state.

use claude_ui::{
    adapters::acp::{Command, adapter_command},
    session::{Session, SessionEvent},
    ui::workspace::{self, Workspace},
};
use domain::{
    chat::{Answer, Entry},
    state::{AppState, Owner},
};
use gpui::{AppContext as _, WindowOptions};
use gpui_component::{Root, Theme, ThemeMode};

fn main() {
    let mut arguments = std::env::args().skip(1);
    let (Some(folder), Some(prompt)) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: chat_view <session-folder> <prompt>");
        std::process::exit(2);
    };
    let folder = std::path::absolute(folder).expect("the folder has a full path");

    gpui_platform::application().with_assets(gpui_kit_assets::Assets).run(move |cx| {
        gpui_component::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        workspace::bind_keys(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();

        let adapter = adapter_command(None, std::env::var_os("PATH").as_deref());
        let session = cx.new(|cx| Session::open(adapter, folder.clone(), cx));
        session.read(cx).send(Command::Prompt(prompt));
        cx.subscribe(&session, |session, event, cx| {
            if !matches!(event, SessionEvent::StateChanged) {
                return;
            }
            let session = session.read(cx);
            for entry in session.chat().entries() {
                if let Entry::Permission(permission) = entry
                    && permission.answer == Answer::Waiting
                    && let Some(option) = permission.options.iter().find(|option| option.allows)
                {
                    let (id, option) = (permission.id.clone(), option.id.clone());
                    session.send(Command::Answer { id, option });
                }
            }
        })
        .detach();

        let window = cx.open_window(WindowOptions::default(), |window, cx| {
            let workspace = cx.new(|cx| {
                let mut workspace = Workspace::new(AppState::default(), None, None, window, cx);
                workspace.add_session(Owner::Project(folder), session, cx);
                workspace
            });
            cx.new(|cx| Root::new(workspace, window, cx))
        });
        cx.spawn(async move |_| {
            window.await.expect("open the window");
        })
        .detach();
    });
}
