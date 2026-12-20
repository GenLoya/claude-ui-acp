//! The app's way to Claude Code, which tests replace.

use std::path::{Path, PathBuf};

use agent_client_protocol::AcpAgentConfig;
use futures::{FutureExt as _, future::BoxFuture};
use gpui::{App, AppContext as _, Entity};

use crate::{
    adapters::acp::{self, Failure, PastSession, Start, adapter_command},
    session::Session,
};

pub type PastSessions = Vec<(PathBuf, Vec<PastSession>)>;

/// `adapter` is the path in the settings, if any.
pub trait Claude {
    fn open(
        &self,
        adapter: Option<&Path>,
        cwd: PathBuf,
        start: Start,
        cx: &mut App,
    ) -> Entity<Session>;

    fn past_sessions(
        &self,
        adapter: Option<&Path>,
        folders: Vec<PathBuf>,
    ) -> BoxFuture<'static, Result<PastSessions, Failure>>;

    /// What to run in a terminal to log in.
    fn login_command(&self, adapter: Option<&Path>) -> String {
        // The adapter brings its own Claude Code.
        format!(
            "{} --cli auth login --claudeai",
            acp::command_line(&adapter_config(adapter))
        )
    }
}

pub struct AcpClaude;

fn adapter_config(adapter: Option<&Path>) -> AcpAgentConfig {
    adapter_command(adapter, std::env::var_os("PATH").as_deref())
}

impl Claude for AcpClaude {
    fn open(
        &self,
        adapter: Option<&Path>,
        cwd: PathBuf,
        start: Start,
        cx: &mut App,
    ) -> Entity<Session> {
        let adapter = adapter_config(adapter);
        cx.new(|cx| Session::open(adapter, cwd, start, cx))
    }

    fn past_sessions(
        &self,
        adapter: Option<&Path>,
        folders: Vec<PathBuf>,
    ) -> BoxFuture<'static, Result<PastSessions, Failure>> {
        acp::list_sessions(adapter_config(adapter), folders).boxed()
    }
}
