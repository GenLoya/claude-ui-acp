//! Finds the command that starts the Claude Code ACP adapter.

use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
};

use agent_client_protocol::AcpAgentConfig;

const PROGRAM: &str = "claude-agent-acp";
const PACKAGE: &str = "@agentclientprotocol/claude-agent-acp";

/// The configured path, else the adapter on `search_path`, else `npx`.
pub fn adapter_command(configured: Option<&Path>, search_path: Option<&OsStr>) -> AcpAgentConfig {
    if let Some(path) = configured {
        return AcpAgentConfig::new(path);
    }
    let program = format!("{PROGRAM}{}", env::consts::EXE_SUFFIX);
    let found = search_path.and_then(|paths| {
        env::split_paths(paths)
            .map(|folder| folder.join(&program))
            .find(|path| path.is_file())
    });
    match found {
        Some(path) => AcpAgentConfig::new(path),
        None => AcpAgentConfig::new(PathBuf::from(if cfg!(windows) { "npx.cmd" } else { "npx" }))
            .args(["-y", PACKAGE]),
    }
}

/// The command as the user would type it, for error messages.
pub fn command_line(command: &AcpAgentConfig) -> String {
    let mut line = command.command().display().to_string();
    for argument in command.arguments() {
        line.push(' ');
        line += argument;
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_the_configured_path_then_the_search_path_then_npx() {
        let empty = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let installed = folder
            .path()
            .join(format!("{PROGRAM}{}", env::consts::EXE_SUFFIX));
        std::fs::write(&installed, "").unwrap();
        let paths = env::join_paths([empty.path(), folder.path()]).unwrap();

        let configured = adapter_command(Some(Path::new("/opt/adapter")), Some(&paths));
        assert_eq!(configured.command(), Path::new("/opt/adapter"));
        assert_eq!(adapter_command(None, Some(&paths)).command(), installed);

        let fallback = adapter_command(None, Some(empty.path().as_os_str()));
        assert!(command_line(&fallback).ends_with(" -y @agentclientprotocol/claude-agent-acp"));
        assert_eq!(adapter_command(None, None), fallback);
    }
}
