//! Desktop notifications.

use domain::state::Owner;
use futures::channel::mpsc::UnboundedSender;

/// What a click on a notification opens.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Session(String),
    Owner(Owner),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub title: String,
    pub body: String,
    pub target: Option<Target>,
}

/// Shows notifications. Whether to show one is not its decision.
pub trait Notifier {
    fn show(&self, toast: Toast);
}

pub struct DesktopNotifier {
    /// Gets the target of each clicked notification. `None` only focuses the app.
    pub clicks: UnboundedSender<Option<Target>>,
}

impl Notifier for DesktopNotifier {
    fn show(&self, toast: Toast) {
        let clicks = self.clicks.clone();
        let clicked = move |target| {
            // The receiver is gone only when the app is closing.
            let _ = clicks.unbounded_send(target);
        };
        // The system's notification service can be slow to answer.
        std::thread::spawn(move || {
            if let Err(error) = show(toast, clicked) {
                eprintln!("cannot show a notification: {error}");
            }
        });
    }
}

#[cfg(windows)]
fn show(
    toast: Toast,
    clicked: impl Fn(Option<Target>) + Send + 'static,
) -> Result<(), Box<dyn std::error::Error>> {
    // The app has no identifier of its own until it has an installer.
    tauri_winrt_notification::Toast::new(tauri_winrt_notification::Toast::POWERSHELL_APP_ID)
        .title(&toast.title)
        .text1(&toast.body)
        .on_activated(move |_| {
            clicked(toast.target.clone());
            Ok(())
        })
        .show()?;
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn show(
    toast: Toast,
    clicked: impl Fn(Option<Target>) + Send + 'static,
) -> Result<(), Box<dyn std::error::Error>> {
    let shown = notify_rust::Notification::new()
        .appname("Claude UI")
        .summary(&toast.title)
        .body(&toast.body)
        .action("default", "Open")
        .show()?;
    // This returns when the notification closes.
    shown.wait_for_action(|action| {
        if action == "default" {
            clicked(toast.target);
        }
    });
    Ok(())
}

#[cfg(target_os = "macos")]
fn show(
    toast: Toast,
    _clicked: impl Fn(Option<Target>) + Send + 'static,
) -> Result<(), Box<dyn std::error::Error>> {
    notify_rust::Notification::new()
        .summary(&toast.title)
        .body(&toast.body)
        .show()?;
    Ok(())
}
