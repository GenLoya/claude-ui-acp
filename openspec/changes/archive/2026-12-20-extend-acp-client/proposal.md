# Proposal

## Why

The app uses only part of what Claude Code offers over ACP, so some things need the terminal: slash commands, images, and renaming, deleting or forking a session. Claude also cannot ask the user questions here, because the adapter turns that tool off for clients that do not support forms. Zed's ACP client covers these cases, and this change brings the same behavior to the app.

## What Changes

- Slash commands: typing `/` at the start of a message lists the commands and skills that the session offers.
- Attachments: images can be pasted, dropped or picked, and go with the message. Other dropped files are mentioned by path.
- Questions: forms that Claude or an MCP server sends show in the chat, and the user can answer or skip them.
- Command output: the output of a command shows as plain terminal text while the command runs, and then its exit code.
- Context use: the input bar shows how full the session's context window is.
- Compaction and notices: the chat shows when Claude compacts the context, and messages about the session that are not part of the conversation.
- Session management: rename, delete and fork a session from its menu.
- Reconnect: "Try again" on a broken session continues it with the chat in place, instead of loading the history again.

**License:** Zed's ACP crates are GPL-3.0 and this app is Apache-2.0. This change reproduces behavior in the app's own code. No Zed code, tests or assets are copied or translated.

**Non-goals (this change):** agents other than Claude Code, passing MCP servers, login and logout inside the app, an ACP message log, ACP v2, forking or rewinding at an earlier message, requests to open a web page, and terminals run by the app for the agent.

## Capabilities

### New Capabilities

- `agent-questions`: forms in which Claude or an MCP server asks the user for input during a session.
- `session-management`: renaming, deleting, forking and reconnecting sessions.

### Modified Capabilities

- `agent-sessions`: adds slash commands, attachments, command output, context use, compaction and notices to the chat.

## Impact

- `crates/domain`: new chat entries and updates in `chat.rs`, and new modules for slash commands and question forms.
- `crates/app`: the ACP adapter (`adapters/acp`), `session.rs`, the `Claude` port, the chat view, the input bar and the sidebar menus.
- Dependencies: the `unstable_session_fork` feature of `agent-client-protocol` 5.9, which is already used, and `base64` for images.
- The saved state does not change.
- Deleting a session removes its history from Claude Code's own store, also for the terminal.
- `docs/acceptance.md` gets the new scenarios.
