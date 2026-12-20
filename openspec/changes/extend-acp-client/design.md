# Design

## Context

See proposal.md for the motivation and the license rule. The ACP client (`crates/app/src/adapters/acp`) runs one adapter process per session, speaks ACP v1, and turns messages into `domain::chat::Update`s that a pure reducer applies.

Zed was read at commit `ea378e1a` (crates `agent_servers` and `acp_thread`) and the Claude adapter at 0.118.1. What they show:

- Zed uses the same SDK (5.9.0). Its client capabilities are the checklist for this change: forms, compaction, notices, and the terminal output extension.
- The adapter sends question forms, compactions, notices and raw command output only to clients that advertise them. It turns `AskUserQuestion` off when forms are not supported.
- The adapter advertises `resume`, `fork`, `delete`, `title` and image prompts, all in v1.
- The adapter never asks the client to run a terminal (`terminal/*`).
- The adapter sends the output of a command while it runs, about every second, but only to a client that advertises `_meta.terminal_output_delta`. Zed advertises `_meta.terminal_output`, and gets the output in one piece with the result. In the recordings, the first output came after about 4 s, so a shorter command still shows its output at its end.

## Goals / Non-Goals

**Goals:**

- Keep Claude-specific knowledge in `translate.rs`, and the chat rules in `domain`.
- Use a feature only if the agent advertises it in `initialize`.

**Non-Goals:**

- Zed's `AgentConnection` trait and its shared process for several sessions. The app has one agent, and one process per session isolates crashes.
- Emulating a terminal, or keeping the colors of command output.

## Decisions

### 1. Own implementation, with Zed as a reference for behavior
The behavior comes from the specs here, the ACP schema and the adapter's source (Apache-2.0). Zed's source is not copied or translated, because that would put the app under GPL-3.0.
- *Alternative:* depend on Zed's crates. Rejected for the license, and because they need its `project`, `terminal` and `editor` crates.

### 2. Capabilities in both directions
`initialize` advertises `elicitation.form`, `session.compaction`, `session.notices` and `_meta.terminal_output_delta`. It does not advertise `terminal`, `elicitation.url`, `subagents` or `plan`. The response is kept as `Features { images, fork, delete, rename, resume }`, and the UI hides what is missing.
- *Alternative:* advertise all that Zed does. Rejected: an agent may then send what the app cannot show.

### 3. Messages carry attachments
`domain::chat::Message` gets `images: Vec<Image { mime_type, data: Arc<[u8]> }>`. `Command::Prompt`, `Update::PromptSent` and `Update::Queued` carry text and images. The steering request accepts the same content blocks as a prompt. The view decodes an image once per message. Other files become `@` mentions, which Claude reads with its own tools, so nothing large is embedded.
- Files are read and checked on the background executor. The format comes from the first bytes, not from the extension.

### 4. Slash commands reuse the mention list
`available_commands_update` fills `Session::commands`. A new `domain::command` finds the query at the cursor and ranks the matches, like `domain::mention`. The input bar has one list that shows either files or commands. A name that the agent sends without `/` gets it when inserted.

### 5. Forms: rules in the domain, inputs in the view
`domain::form` holds the fields, their limits, the validation and the answers. `Entry::Form` sits in the chat like `Entry::Permission`, and both make the state `NeedsYou`. The ACP layer keeps one responder per form and answers `accept`, `decline` (Skip) or `cancel`. Stopping a turn or a broken connection cancels the open ones. `Permissions` becomes a store of open requests for both kinds.
- The inputs live in a view entity, so a redraw of the chat does not lose what was typed. A field of unknown type is kept as `Unsupported`.

### 6. Command output
The translator reads three fields of a tool call's `_meta`. `terminal_output_delta` is added to the end, `terminal_output` replaces what was shown, and `terminal_exit` brings the exit code, which can be unknown. They go in `ToolCall::output` and not in its content, because later updates replace the content. Control sequences are removed by a small function in the domain. Only the last 1 MB is kept.
- *Alternative:* a terminal emulator, as in Zed. Rejected: Claude Code runs commands without a terminal, so there is little to emulate.
- Task 3.1 records how the real adapter sends a command that fails and one that goes to the background, and the transcripts become fixtures.

### 7. Context, compaction and notices
`usage_update` sets `Session::context { used, size }`. `Entry::Compaction` is keyed by the compaction id, and later updates change the same entry. Notices are kept in the session and not in the chat, because they are not history. They go away when dismissed or when the session closes.

### 8. Managing sessions
- **Rename** and **delete** use the session's own connection when it is open. Otherwise a short-lived adapter process does it, like `session/list`. Both are methods of the `Claude` port, so tests use the fake.
- **Delete** first drops the running session, waits until its adapter has ended, and then deletes in a short-lived process. Otherwise the adapter could write the history again. The row leaves the list only after success.
- **Fork** gets a new `Start::Fork { session_id, role }`. One new adapter process sends `session/fork`, which returns the new id without history, and then `session/load` for that id, which replays it. The process then stays as the fork's own. The bot's role is sent in both requests.
- **Reconnect** gets `Start::Reconnect { session_id, role }`, which uses `session/resume`. That request replays nothing, so the `Session` keeps its `Chat` and only replaces the connection. A session without a message starts again as a new one. Without the `resume` feature, the app loads the history into an empty chat, as it does today.

### 9. SDK feature
Forking needs the cargo feature `unstable_session_fork`. The types can change, so they are used in one function. The crate version stays pinned by `Cargo.lock`.

## Risks / Trade-offs

- [The line between "behavior like Zed" and copied code can blur] → Work from the specs and the schema. Keep no Zed source in the repository.
- [Fork is unstable, and forks while Claude writes could miss the last lines] → The action is off while the session works, and hidden when the agent does not advertise it.
- [Deleting is permanent and also affects the terminal] → The confirmation says so, and the action needs two steps.
- [A session can be open in a terminal at the same time] → Rename is safe. The confirmation for delete warns about it.
- [Enabling forms changes what Claude does: it will ask more and wait] → Waiting sessions already notify, and Skip always lets the turn go on.
- [Images make messages large in memory] → 5 MB per image, and the data is shared, not cloned. The limit is the app's own and is tried with a real session in task 2.5.
- [Short-lived processes for rename and delete take a few seconds] → The row shows that it is busy.

## Migration Plan

Nothing to migrate. Reverting the code restores the old behavior. Deleted sessions cannot be restored.
