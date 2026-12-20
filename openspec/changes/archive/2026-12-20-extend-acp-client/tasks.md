# Tasks

## 1. Protocol base

- [x] 1.1 Advertise forms, compaction, notices and `_meta.terminal_output_delta` in `initialize`, and keep the agent's `Features`; verify with a fake adapter that checks the request, and one that advertises nothing
- [x] 1.2 Enable `unstable_session_fork`; verify that the workspace builds and clippy has no warnings

## 2. Commands and attachments

- [x] 2.1 `domain::command`: find the query at the start of a message and rank the matches; verify with unit tests, including a slash inside a message
- [x] 2.2 Show commands in the input bar's list, with Enter, Tab, Escape, arrows and the input hint; verify with window tests for picking a command and for an update of the list
- [x] 2.3 Carry images through `Message`, prompts, queued messages and loaded history; verify with translator and reducer tests, and a fake adapter that receives an image in a prompt and in a steering request
- [x] 2.4 Add, show and remove attachments by paste, drop and picker, with the limits on format and size, and mentions for other files; verify with unit tests of the checks and window tests for paste, drop, removal and sending without text
- [x] 2.5 Show images in chat messages, and try the size limit; verify with a real session that describes a pasted image and one close to 5 MB

## 3. Chat content

- [x] 3.1 Record real transcripts of a slow command that fails, a background command and `/compact`, and save them without private data as fixtures; verify that they parse in a translator test
- [x] 3.2 Show command output as it arrives, with its exit code and without control sequences; verify with unit tests for the removal and the 1 MB limit, the fixtures from 3.1, and a window test with Markdown in the output
- [x] 3.3 Show the context use in the input bar, with the tooltip and the warning level; verify with a unit test for the levels and a window test
- [x] 3.4 Show compactions with their state and collapsed summary; verify with reducer tests for done, failed and cancelled, and the fixture from 3.1
- [x] 3.5 Show and dismiss notices above the input; verify with a window test that the chat entries do not change

## 4. Questions

- [x] 4.1 `domain::form`: fields, defaults, limits, validation and answers; verify with unit tests for every field type, required fields and an unknown type
- [x] 4.2 Receive and answer forms over ACP, next to the permission requests, and cancel the open ones on stop and on failure; verify with a fake adapter for accept, decline, cancel and two forms at once
- [x] 4.3 Show the form in the chat, and its answers afterwards, with the "needs you" state, marker and notification; verify with window tests for one choice, several choices, the free answer, skip and a missing required field
- [x] 4.4 Verify with a real session that Claude asks a question with options, gets the answer and goes on

## 5. Session management

- [x] 5.1 Add rename and delete to the `Claude` port, over the open connection or a short-lived process; verify with fake adapter tests for success and failure
- [x] 5.2 Session menu in the sidebar with Rename and Delete, for projects and bots, with the confirmation and the busy state; verify with window tests for an open, a past and a running session, a failed deletion and a bot's current chat
- [x] 5.3 `Start::Fork` and the Fork action, also for bots; verify with a fake adapter for the order of the requests, and window tests for the new tab, the bot's new current chat and the disabled action
- [x] 5.4 `Start::Reconnect` keeps the chat on "Try again"; verify with a window test that each message shows once, and one for a session that is gone
- [x] 5.5 Verify with real sessions in a temporary project that rename survives a restart, a fork has the history and leaves the original unchanged, delete removes the session, and a killed adapter reconnects and goes on

## 6. Integration

- [x] 6.1 Run every scenario of the change on Linux and record the results in `docs/acceptance.md`; verify that the existing and new tests pass, and that clippy has no warnings
