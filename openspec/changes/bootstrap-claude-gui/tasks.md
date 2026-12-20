# Tasks

## 1. Foundation and spikes

- [x] 1.1 Create the Cargo workspace with `crates/domain` and `crates/app`, `.gitignore`, `rust-toolchain.toml` and a README with build/run steps; verify `cargo test -p domain` passes on an empty test
- [x] 1.2 Spike: add `gpui` and `gpui_platform` 0.3 as gpui.rs describes, plus `gpui-component` 1.0 with `tree-sitter-rust`; open a window with one `Editor` loaded from a `.rs` file; verify it builds and shows Rust highlighting on Linux (record the locked versions in the README)
- [x] 1.3 Spike: spawn the ACP adapter (discovery order from design §3), `initialize`, `session/new` in a temp folder, send "say hi", print streamed updates, then call `quota/status`; verify the transcript and quota JSON are printed (save them as test fixtures under `crates/app/tests/fixtures/acp/`)

## 2. App shell and persistence (app-shell)

- [x] 2.1 Domain: `AppState` schema (projects, bots, reminders, settings, layout) with a `version` field, plus load/save with atomic rename and a refusal on unknown future versions; verify with unit tests for round-trip, corrupt-file and future-version cases
- [x] 2.2 Build the window layout: left sidebar, center tab strip, right panel with Git/Files tabs, status bar, toggles and resizable splits; verify manually that toggling panels resizes the center area
- [x] 2.3 Build the tab model (chat or file tabs: activate, reorder, close) and persist and restore open tabs, dropping missing files; verify with a test for the missing-file restore case and a manual restart check

## 3. Agent sessions (agent-sessions)

- [x] 3.1 Domain: `SessionState` transitions and the chat-entry reducer `apply(update)` covering message chunks, thoughts, tool calls with diffs, plan, permission request, turn end and cancel; verify with unit tests replaying the 1.3 fixtures
- [x] 3.2 ACP adapter module: process spawn and discovery, v1 client connection (`Client.v1()…connect_with`), fs read/write handlers, an extension translator for `quota/*` and the `_meta.claudeCode` subagent links, and errors that include the command and stderr; verify with an integration test (ignored by default) against a real adapter, plus a unit test of the translator on fixtures
- [x] 3.3 Chat view: Markdown messages (`gpui-component::text`), collapsed thoughts, tool-call cards with collapsible diffs (`gpui-component::diff`), plan, clickable file paths, working indicator; verify manually against a real session
- [x] 3.4 Input bar: send, `@` file mention picker, queued steering message, stop (ACP cancel), model and mode pickers from advertised options; verify manually that steer, stop and model switch work
- [x] 3.5 Inline permission prompts that answer with the selected option and drive the needs-you state; verify manually that a Bash command prompt resumes the turn after approval
- [x] 3.6 Login-required and adapter-failure states in the chat tab; verify by running with a bogus adapter path and seeing the error with command and stderr
- [x] 3.7 Resume: list past sessions via `session/list` and reopen with `session/load`; verify that after an app restart a past session reopens with its history

## 4. Projects (projects)

- [x] 4.1 Add a project via the native folder picker, with dedupe, removal (no file deletion) and a missing-folder warning; verify with domain unit tests for dedupe and remove, plus a manual folder-picker check
- [x] 4.2 Sidebar project items listing sessions with state, title and last activity, plus a new-session action; selecting one opens or focuses its tab; verify manually with two sessions in one project
- [x] 4.3 Active-project tracking from the focused tab, driving the right panel; verify manually that switching tabs across projects switches the Git and Files views

## 5. Bots (bots)

- [x] 5.1 Domain: Bot entity and validation (existing folder, non-empty name); verify with unit tests
- [x] 5.2 Bot create/edit/delete dialog (name, folder, role prompt, model, avatar) and Bots section items with state, last activity and a summary line; verify manually that create, edit and delete persist across restart
- [x] 5.3 Bot chat: start with `systemPrompt` append and the bot's model, resume the primary session, "New chat" switches the primary, and deleting a bot stops its session; verify manually that the role applies without appearing as a user message

## 6. Usage limits (usage-limits)

- [x] 6.1 Domain: `UsageWindow` set from quota status, expiry when the reset passes, countdown formatting ("2h 59m", "5d 12h") and warning/exhausted levels; verify with unit tests including the expired-window case
- [x] 6.2 Status bar meters with tooltip of the exact reset time, a "limits unavailable" item, a refresh action, a 1-minute tick, and wiring to `quota/status` on connect and `quota/status_update` pushes; verify against the 1.3 fixture and a live subscription login

## 7. Subagents (subagents)

- [x] 7.1 Domain: parse and write subagent definition files (frontmatter plus body, unknown keys preserved, malformed reported with a reason); verify with unit tests including round-trip and malformed cases
- [x] 7.2 Subagents view listing user and project scope, with create (name-clash refusal), edit, delete with confirm, open raw file, and live reload via the watcher; verify manually that a file created in `.claude/agents` from outside appears in the list
- [x] 7.3 Nested subagent blocks in chat (type, description, state, tool activity, collapsed result) and a running-subagent count on the tab; verify by asking a session to run a subagent and checking that the block changes from running to done

## 8. Notifications and reminders (notifications)

- [x] 8.1 Domain: notification decision rules (event kind toggles, mute, focused-chat suppression) and the unseen/needs-you markers; verify with unit tests for each suppression rule
- [x] 8.2 Notifier adapter: WinRT toasts with activation routing to focus the window and open the target, and `notify-rust` elsewhere; verify manually on Linux that a background permission request raises a toast and clicking it opens the chat
- [x] 8.3 Sidebar needs-you markers and the Projects header count, cleared on open; plus a notification settings panel; verify manually
- [x] 8.4 Domain: reminder schedules (one-off, daily, weekly on weekdays) with `next_fire` and missed-on-launch handling; verify with unit tests including the Monday/Friday case and DST edges
- [x] 8.5 Reminders UI (create/edit/enable/disable/delete, optional project or bot link), a single timer armed to the earliest fire, missed reminders raised on launch; verify manually with a reminder 1 minute out and one missed across a restart

## 9. Git panel (git-panel)

- [x] 9.1 Git adapter: parse porcelain v2 status and numstat, branch or detached short id, and stage/unstage/discard (`clean` for untracked)/commit with stderr surfaced; verify with tests against a temp repo created in the test
- [x] 9.2 Git panel UI: working-tree and staged lists with counts, per-file and all actions, discard confirmation, commit box with Ctrl/Cmd+Enter and disabled state, error display, not-a-repo state, and debounced refresh on watch events; verify manually that an agent edit shows up within 2 s and a commit clears the staged list
- [x] 9.3 Read-only diff tab opened from a change entry; verify manually that it shows the diff against the index

## 10. Files and editor (file-explorer, file-editor)

- [x] 10.1 File tree: lazy gitignore-aware listing, folders first, show-ignored toggle, live updates via the watcher, refresh, open on click, reveal active file, reveal in OS file manager; verify manually that a file an agent creates appears within 2 s
- [x] 10.2 Quick open with `nucleo-matcher` over non-ignored files; verify manually that "notpy" finds `src/notes.py`
- [x] 10.3 Editor tabs: open via standalone buffer with grammar by extension or plain-text fallback, binary/large-file notice with "open externally", save (Ctrl/Cmd+S), unsaved marker, close prompt; verify with a unit test for binary/size detection and a manual save check
- [x] 10.4 External change handling: reload clean buffers, conflict banner for dirty ones; verify manually by having an agent edit an open file in both states
- [x] 10.5 Confirm no language servers start: verify by opening `.rs`, `.ts` and `.py` files and checking that no LSP child processes run under the app on Linux

## 11. End-to-end check

- [x] 11.1 Walk through every spec scenario on Linux, with a real Claude subscription login where the scenario needs Claude, recording pass or fail per scenario in `docs/acceptance.md`; verify that all pass or have a linked follow-up

Windows is checked in a separate change: https://github.com/GenLoya/claude-ui-acp/issues/1
