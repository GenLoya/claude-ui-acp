## Why

Running Claude Code only in a terminal makes it hard to keep several projects, long-lived bots, subagents and usage limits in view at once. Krill (craftowen/krill) shows the shape of a native GPUI workspace for this, but it carries far more than one person needs. This change builds a personal, native Claude Code desktop app: Rust + GPUI (Zed's UI framework, from gpui.rs) with the `gpui-component` code editor, talking to Claude Code over the Agent Client Protocol (ACP), and keeping only the features listed below.

## What Changes

- New greenfield Rust/GPUI desktop app with a Krill-like layout: left sidebar (Bots, Projects), center tabbed area (agent chats and files), right panel (Git, Files), and a bottom status bar.
- Claude Code sessions run through an ACP agent process (the Claude Code ACP adapter) and render as a structured chat: messages, tool calls, permission prompts, steering, model selection and stop.
- Projects: add or remove local folders and open several sessions per project.
- Bots: named, persistent agents (name, folder, role prompt, model) with their own chat that survives app restarts. No automations or schedules on bots.
- Status bar shows Claude usage-limit windows (5-hour and weekly use, with reset countdowns) when Claude Code reports them.
- Subagents: list, create, edit and delete Claude Code subagent definitions (user and project scope), and show subagents that are running inside a session.
- Notifications: desktop notifications when a session needs input, finishes or fails, plus user-scheduled reminder notifications (one-off or repeating).
- Git panel: working tree and staged changes with stage, unstage, discard and commit for the active project.
- File explorer: a project file tree with open, reveal and refresh.
- File editor: open files in tabs using `gpui-component`'s code editor, with view, edit and save. Syntax highlighting works without a language server.

**Non-goals (this change):** LSP or any language-server features, bot automations or scheduled agent runs, git worktrees per task, a built-in terminal, a mobile companion, multi-account switching, agents other than Claude Code, artifacts, and push, pull or PR flows.

## Capabilities

### New Capabilities
- `app-shell`: window layout, sidebar, center tabs, right panel, status bar, and persisted app state.
- `agent-sessions`: starting, driving and rendering Claude Code sessions over ACP, including permissions, steering and stop.
- `projects`: registering local project folders and listing their sessions.
- `bots`: defining persistent named agents and chatting with them.
- `usage-limits`: collecting and showing Claude usage-limit windows in the status bar.
- `subagents`: managing subagent definition files and showing running subagents.
- `notifications`: session-event notifications and scheduled reminder notifications.
- `git-panel`: viewing and committing working-tree changes for a project.
- `file-explorer`: browsing a project's file tree.
- `file-editor`: opening, editing and saving files in editor tabs without LSP.

### Modified Capabilities
(none: greenfield project)

## Impact

- New Cargo workspace in this repository. UI dependencies come from crates.io: `gpui` and `gpui_platform` 0.3 (per gpui.rs) and `gpui-component` 1.0 (widgets, code editor, diff, tree, Markdown), which pins `gpui =0.3.0`.
- **License:** `gpui` and `gpui-component` are Apache-2.0. No GPL code from Zed is used.
- Runtime requirements: the Claude Code ACP adapter `@agentclientprotocol/claude-agent-acp`, either as its standalone release executable or installed through npm with Node.js, a logged-in Claude Code, and `git` on PATH.
- Target platform: Linux is verified in this change. The code supports Windows, which is verified in a separate change (https://github.com/GenLoya/claude-ui-acp/issues/1). macOS should keep building where GPUI supports it but is not verified.
