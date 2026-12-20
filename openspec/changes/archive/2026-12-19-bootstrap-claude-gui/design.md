# Design

## Context

The repository is empty apart from `openspec/`, so this is a greenfield build. Rust 1.95 is installed. This change is verified on Linux, and Windows in a separate change (https://github.com/GenLoya/claude-ui-acp/issues/1). See proposal.md for motivation and scope, and `specs/` for the required behavior.

Facts that shape the design, checked on 2026-12-18:
- Claude Code's ACP adapter, `@agentclientprotocol/claude-agent-acp` (v0.118), is a Node program. Each release also ships a standalone executable that needs no Node. On Windows, `CLAUDE_CODE_EXECUTABLE` can point it at an existing `claude.exe`.
- The adapter supports `session/new` with a `systemPrompt` parameter, `session/load`, `session/resume` and `session/list`.
- The adapter answers a `quota/status` request and pushes `quota/status_update` notifications. These carry the 5-hour, weekly and per-model weekly windows with usage and reset time, sourced from Claude Code's `rate_limit_event` and its `/usage` data. The `/usage` read goes through a live session, so before the first session on a connection `quota/status` has no windows to return (read in the adapter source; spike 1.3 only queried it after a turn).
- The adapter emits subagent activity as tool calls. On ACP v1 a subagent is a call of the `Agent` tool: its title is the description, its raw input has the `subagent_type`, and its status is the subagent's. The calls the subagent makes carry `_meta.claudeCode.parentToolUseId` (recorded in `edit_permission_subagent.jsonl`). `_subagent_status` exists only on the draft ACP v2.
- `session/new` returns `configOptions`: select options for the model, effort, fast mode and permission mode, each with its current value (recorded in the 1.3 fixture).
- `gpui` 0.3 and `gpui_platform` 0.3 are published on crates.io (gpui.rs), Apache-2.0. On Windows, `gpui_platform` uses Win32 and DirectWrite. Zed's `editor`, `ui` and `language` crates are GPL-3.0, are not on crates.io, and are built against Zed's in-tree gpui, so they cannot be mixed with the crates.io `gpui`.
- `gpui-component` 1.0 (Apache-2.0, longbridge/gpui-kit) depends on `gpui =0.3.0`. It provides a code `Editor` with tree-sitter highlighting (per-language features), search/replace and undo/redo, plus `diff`, `tree`, `dock`, `resizable`, `sidebar`, `tab`, `status_bar`, `notification`, `dialog`, `menu`, `list`, `text` (Markdown) and themes.
- The Rust crate `agent-client-protocol` (5.9) provides the ACP types and client connection.

## Goals / Non-Goals

**Goals:**
- One native GPUI process. Claude Code runs only through the adapter's child processes.
- Domain rules (session state, reminder schedules, subagent definition format, usage windows, persisted state) live in a crate with no GPUI dependency, so they can be unit-tested.
- Reuse `gpui-component` for the editor, UI kit, theme, Markdown and diff view, instead of building those.

**Non-Goals:**
- No plugin or extension system, and no support for other agents. There is a single ACP adapter, though nothing Claude-specific leaks outside the ACP adapter module.
- No background service. Reminders fire only while the app runs, and missed ones are caught up on launch, as the spec says.
- No dependency on any Zed git crates.

## Decisions

### 1. Cargo workspace with two crates
- `crates/domain`: plain Rust with no GPUI. It holds the entities (Project, Bot, SessionRef, SessionState, Reminder, SubagentDef, UsageWindow), pure logic (next reminder fire time, state transitions, frontmatter parse and format, countdown formatting), and the persisted state schema.
- `crates/app`: the GPUI binary. It has `ui/` (views: sidebar, tabs, chat, git panel, file tree, status bar, dialogs), `adapters/` (acp, git, fs_watch, store, notifier, scheduler), and `main.rs` for composition.
- Ports (traits) exist only where a test needs a fake: the ACP connection (chat state machine tests) and the notifier. Time is passed in as `now` parameters, not as a clock trait.
- *Alternative:* a full hexagonal crate per adapter. Rejected because there is one implementation of each, which would add ceremony without value.

### 2. GPUI from crates.io plus `gpui-component`
Following gpui.rs: `gpui = "0.3"` and `gpui_platform = "0.3"` (with `font-kit,wayland,x11`, which are harmless on Windows), and `gpui-component = "1.0"` with `tree-sitter` features for a fixed language set (Rust, TS/JS, JSON, TOML, YAML, Markdown, Python, Go, C#, CSS/HTML, Bash). `gpui_platform::application()` starts the app. Versions are pinned in `Cargo.lock`. `gpui` moves together with `gpui-component`, whose `=` pin dictates the version.
- File tabs use `gpui-component`'s `Editor`/`EditorState` in code mode with line numbers. We load and save through our own fs code. It has no LSP: nothing starts a language server, which satisfies the "no language server" requirement.
- The diff tab and chat tool-call diffs use `gpui-component::diff`. Chat Markdown uses `gpui-component::text`.
- *Alternative:* Zed's `editor` crate from a Zed git revision. Rejected because it needs Zed's in-tree gpui (conflicting with crates.io gpui), carries `Project`/LSP machinery, and is GPL-3.0. *Alternative:* a fork of Zed. Rejected for its size and the cost of upgrades.
- Task 1.2 is a spike proving that `gpui-component`'s `Editor` with Rust highlighting runs on Linux. Windows is in the separate change.

### 3. ACP client in Rust and one adapter process per session
`adapters/acp` spawns the adapter, connects over stdio with `agent-client-protocol`'s v1 client builder (`Client.v1()…connect_with(AcpAgent, …)`, feature `process`) on the GPUI background executor, and implements the client side: session updates, permission requests, and `fs/read_text_file` and `fs/write_text_file` against the real disk.
- One process per live session isolates crashes, and stopping a session is just killing its process. `session/list` runs in an adapter process of its own, which ends after the answer: at launch, and when a project is added. Usage limits are read with `quota/status` through live session connections, so the status bar shows "limits unavailable" from launch until the first session opens.
- A message sent during a turn goes through the adapter's `_session/steering` request with `idleBehavior: promptRequired`. The agent reads it after its current step. If the turn has just ended, the adapter answers `promptRequired` and the app sends the message as a normal prompt. The chat shows it as queued until that answer.
- Adapter discovery order is: a configured path from settings, then `claude-agent-acp` on PATH, then `npx -y @agentclientprotocol/claude-agent-acp`. The command used is shown in error messages, as the agent-sessions spec requires.
- The model and mode pickers are built from the session's advertised `configOptions`. We do not hard-code model or mode names.
- Messages outside the typed stable API (`quota/*` and the `_meta.claudeCode` subagent links) are handled as raw JSON, parsed into domain types in a single translator module. Unknown messages are logged and ignored.
- The bot role prompt goes in `session/new`'s `systemPrompt` in append form, and the bot model is applied through the session's model selection.
- *Alternative:* driving `claude` in a PTY as Krill does. Rejected because it cannot provide the structured chat, inline permission prompts or quota events the specs require.

### 4. Chat state as a reducer
Each session is a GPUI `Entity<Session>` that holds an ordered list of entries (user message, agent message, thought, tool call with nested subagent entries, plan, permission request) and a `SessionState`. Incoming ACP updates pass through one `apply(update)` function, which is pure and unit-tested with recorded update sequences. Views only render the model.

### 5. Persistence as one JSON state file
`%APPDATA%/claude-ui/state.json` (via `dirs`) holds projects, bots, reminders, settings and layout. Each write goes to a temp file that is then renamed, so a crash never leaves it half-written. The file carries a `version` field, and loading an unknown future version refuses to overwrite it. Session history is not copied: it stays in Claude Code's own store and is read through `session/list` and `session/load`.
- *Alternative:* SQLite. Rejected because the data is small and single-writer, so a database adds no value.

### 6. Git through the `git` CLI
`git status --porcelain=v2 -z`, `git diff --numstat` (working tree and `--cached`), and `add`, `restore --staged`, `restore`/`clean -f -- <path>` and `commit -F -` all run on the background executor. Refresh is debounced (300 ms) on fs-watch events and on session tool-call completion.
- *Alternative:* `git2` or Zed's `git` crate. Rejected: hooks and credential behavior differ from the CLI, and the CLI is already required.

### 7. Files: `ignore` + `notify`
The tree reads one directory at a time with `ignore::WalkBuilder` (max depth 1, gitignore-aware). One recursive `notify` watcher on the active project feeds tree updates and Git refresh. Each file tab watches its own file's folder, so that files of other projects also reload or show a conflict. Quick open walks the non-ignored files each time it opens, and matches with `nucleo-matcher`. Size limit for opening a file: 5 MB. A NUL byte in the first 8 KB marks a file as binary.

### 8. Notifications
On Windows, `tauri-winrt-notification` shows the toasts, and its activation callback sends a message back to the GPUI main thread to focus the window and open the target chat. On Linux, `notify-rust` shows the toast and reports clicks through its default action. On macOS it shows the toast without click routing (unverified). The `Notifier` port takes `{title, body, target}` and decides nothing itself. The suppression rules (focused chat, mute, per-kind toggles) live in the domain.

### 9. Scheduled reminders
`domain::reminder::next_fire(schedule, after: DateTime<Local>)` computes fire times with `chrono`. The app keeps a single GPUI timer set to the earliest next fire, or to one minute if that is sooner, which also moves the reset countdowns. On launch, overdue reminders raise one "missed" notification each and are re-armed, as the notifications spec requires.

### 10. Subagent definitions
Definition files are parsed and written in `domain::subagent` as YAML frontmatter (`name`, `description`, `tools`, `model`) plus a Markdown body, via `serde_yaml`. Fields we don't model are kept on write. The Agents tab of the right panel lists them. Its own watchers cover `~/.claude/agents` and the active project's `.claude/agents`.

### 11. UI kit and look
We use `gpui-component` widgets and its dark theme. The layout follows the Krill screenshot: sidebar about 300 px, right panel about 380 px, both resizable. Status bar items: the usage meters on the left; the running-session count and needs-you count on the right.

## Risks / Trade-offs

- [`gpui` is pre-1.0 and `gpui-component` pins an exact `gpui` version, so upgrades must move both together] → Lock versions, upgrade deliberately, and keep editor glue in `ui/editor_tab.rs`.
- [`gpui-component`'s editor is simpler than Zed's (for example, multi-cursor and go-to-line are not guaranteed)] → The file-editor spec requires only find/replace and undo/redo. Add more only if needed.
- [Long cold builds of GPUI and tree-sitter grammars] → Build `domain` separately for fast tests, enable only the needed grammar features, and use the `dev` profile with `opt-level=1` for deps.
- [`quota/*` and the `_meta` subagent links are unstable or adapter extensions and may change] → Isolate them in the translator module, degrade to "limits unavailable" or plain tool-call rendering, and pin a minimum adapter version that we check at `initialize`.
- [One adapter process per session uses memory (about 100 MB+ each with Node)] → Acceptable for personal use. Idle sessions can be closed and later resumed via `session/load`.
- [Windows toast activation needs an AppUserModelID, which needs an installed shortcut] → During development, use PowerShell's AUMID fallback so toasts still show. Click routing on Windows is verified in the separate change.
- [Agent edits racing user edits in open buffers] → Handled by the file-editor conflict banner. We never auto-merge.

## Migration Plan

None, because this is a greenfield app. For rollback, delete the state file. The app never writes into Claude Code's own data except subagent definition files, which the user edits on purpose.

## Open Questions

- Whether to bundle the standalone adapter executable next to the app later, or keep relying on discovery. This doesn't affect any spec.
