//! The app's way to Claude Code, which tests replace.

use std::path::{Path, PathBuf};

use agent_client_protocol::AcpAgentConfig;
use futures::{FutureExt as _, future::BoxFuture};
use gpui::{App, AppContext as _, Entity};

use crate::{
    adapters::acp::{self, Failure, History, Start, adapter_command},
    session::Session,
};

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
    ) -> BoxFuture<'static, Result<History, Failure>>;

    /// Goes on with a session whose connection broke.
    fn reconnect(
        &self,
        adapter: Option<&Path>,
        session: &Entity<Session>,
        start: Start,
        cx: &mut App,
    );

    /// Renames a session that does not run here.
    fn rename(
        &self,
        adapter: Option<&Path>,
        session_id: String,
        title: String,
    ) -> BoxFuture<'static, Result<(), Failure>>;

    /// Deletes the history of a session that does not run any more.
    fn delete(
        &self,
        adapter: Option<&Path>,
        session_id: String,
    ) -> BoxFuture<'static, Result<(), Failure>>;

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
    ) -> BoxFuture<'static, Result<History, Failure>> {
        acp::list_sessions(adapter_config(adapter), folders).boxed()
    }

    fn reconnect(
        &self,
        adapter: Option<&Path>,
        session: &Entity<Session>,
        start: Start,
        cx: &mut App,
    ) {
        let adapter = adapter_config(adapter);
        session.update(cx, |session, cx| session.reconnect(adapter, start, cx));
    }

    fn rename(
        &self,
        adapter: Option<&Path>,
        session_id: String,
        title: String,
    ) -> BoxFuture<'static, Result<(), Failure>> {
        acp::rename_session(adapter_config(adapter), session_id, title).boxed()
    }

    fn delete(
        &self,
        adapter: Option<&Path>,
        session_id: String,
    ) -> BoxFuture<'static, Result<(), Failure>> {
        acp::delete_session(adapter_config(adapter), session_id).boxed()
    }
}
