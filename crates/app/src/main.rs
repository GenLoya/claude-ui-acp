use std::rc::Rc;

use domain::state::{AppState, StateError};
use gpui::{AppContext as _, SharedString, TitlebarOptions, WindowOptions};
use gpui_component::{Root, Theme, ThemeMode};

use claude_ui::{
    adapters::notifier::DesktopNotifier,
    assets::Assets,
    claude::AcpClaude,
    ui::workspace::{self, Services, Workspace},
};
use futures::channel::mpsc::unbounded;

fn main() {
    let path = dirs::config_dir().map(|dir| dir.join("claude-ui").join("state.json"));
    let (state, notice) = match path.as_deref().map(AppState::load) {
        Some(Ok(state)) => (state, None),
        Some(Err(error)) => (AppState::default(), Some(error)),
        None => (AppState::default(), None),
    };
    // A corrupt file is kept aside on save. Any other unreadable file stays as it is.
    let path = path.filter(|_| matches!(notice, None | Some(StateError::Corrupt { .. })));
    let notice = notice.map(|error| SharedString::from(error.to_string()));

    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            workspace::bind_keys(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Claude UI".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let window = cx.open_window(options, |window, cx| {
                let (clicks, clicked) = unbounded();
                let services = Services {
                    claude: Rc::new(AcpClaude),
                    notifier: Rc::new(DesktopNotifier { clicks }),
                    state_path: path,
                    home: dirs::home_dir(),
                };
                let workspace = cx.new(|cx| {
                    let mut workspace = Workspace::new(state, services, notice, window, cx);
                    workspace.follow_clicks(clicked, window, cx);
                    workspace
                });
                cx.new(|cx| Root::new(workspace, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(error) = window.await {
                    eprintln!("cannot open the main window: {error}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}
