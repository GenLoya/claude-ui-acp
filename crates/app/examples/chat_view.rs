//! Shows a real turn in the app's window:
//! `cargo run -p claude-ui --example chat_view -- <session-folder> <prompt>`
//!
//! It saves no app state.

use std::rc::Rc;

use claude_ui::{
    adapters::{acp::Start, notifier::DesktopNotifier},
    claude::{AcpClaude, Claude as _},
    ui::workspace::{self, Services, Workspace},
};
use domain::state::{AppState, Owner};
use futures::channel::mpsc::unbounded;
use gpui::{AppContext as _, WindowOptions};
use gpui_component::{Root, Theme, ThemeMode};

fn main() {
    let mut arguments = std::env::args().skip(1);
    let (Some(folder), Some(prompt)) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: chat_view <session-folder> <prompt>");
        std::process::exit(2);
    };
    let folder = std::path::absolute(folder).expect("the folder has a full path");

    gpui_platform::application()
        .with_assets(claude_ui::assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            workspace::bind_keys(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();

            let start = Start::New {
                role: None,
                model: None,
            };
            let session = AcpClaude.open(None, folder.clone(), start, cx);
            session.read(cx).prompt(prompt);

            let (clicks, _) = unbounded();
            let window = cx.open_window(WindowOptions::default(), |window, cx| {
                let workspace = cx.new(|cx| {
                    let services = Services {
                        claude: Rc::new(AcpClaude),
                        notifier: Rc::new(DesktopNotifier { clicks }),
                        state_path: None,
                        home: None,
                    };
                    let mut workspace =
                        Workspace::new(AppState::default(), services, None, window, cx);
                    workspace.add_session(Owner::Project(folder), session, window, cx);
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
