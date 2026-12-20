# agent-sessions Specification

## Purpose

Runs Claude Code sessions through an ACP agent process and renders them as a structured chat with tool calls, permission prompts, steering, model choice and stop.

## Requirements

### Requirement: Start a session over ACP
The system SHALL start Claude Code sessions by spawning the Claude Code ACP adapter as a child process, speaking ACP over its stdio, with the session's working directory set to the owning project or bot folder.

#### Scenario: New session in a project
- **WHEN** the user creates a new session in a project
- **THEN** the system initializes ACP, opens a new session rooted at the project folder, and opens a chat tab for it

#### Scenario: Adapter missing or fails to start
- **WHEN** the adapter process cannot be spawned or exits during initialization
- **THEN** the chat tab shows an error with the failing command and its stderr output, and no session is listed as running

#### Scenario: Not logged in
- **WHEN** the adapter reports that authentication is required
- **THEN** the chat shows that Claude Code needs a login and how to run it, and does not send the prompt

### Requirement: Structured chat rendering
The chat SHALL render user messages, streamed agent text as Markdown, thinking blocks (collapsed), tool calls with their status and file diffs, and the agent's plan.

#### Scenario: Streaming reply
- **WHEN** the agent streams message chunks
- **THEN** the text appears incrementally in one agent message and the tab shows a working indicator until the turn ends

#### Scenario: Tool call with edit
- **WHEN** the agent reports a tool call that edits a file
- **THEN** the chat shows the tool call with its status and a collapsible diff, and clicking the file path opens it in a file tab

### Requirement: Prompting, steering and stop
The user SHALL be able to send prompts, mention files with `@`, queue a steering message while a turn runs, and stop a running turn.

#### Scenario: Steer during a turn
- **WHEN** the user submits a message while a turn is running
- **THEN** the message is shown as queued and is sent to the agent as soon as the agent accepts it

#### Scenario: Stop
- **WHEN** the user presses stop during a turn
- **THEN** the system sends an ACP cancel and the turn ends with a cancelled state

### Requirement: Permission prompts
The system SHALL show each ACP permission request inline with the options the agent offers, and SHALL send the chosen option back.

#### Scenario: Approve a command
- **WHEN** the agent requests permission to run a command
- **THEN** the chat shows the command and the offered options, the session state becomes "needs you", and choosing an option resumes the turn

### Requirement: Model and mode selection
The chat input SHALL offer the models and modes that the agent advertises, and SHALL apply a selection to the session.

#### Scenario: Switch model
- **WHEN** the user picks a different model in the input bar
- **THEN** the system sets that model on the session and later turns use it

### Requirement: Session state
Each session SHALL expose one state from: working, needs-you, done, failed, idle. Sidebar items, tab titles and notifications SHALL read it from there.

#### Scenario: Turn completes
- **WHEN** a turn ends normally
- **THEN** the session state becomes done and the sidebar item shows the done indicator

### Requirement: Resume sessions
The system SHALL list past sessions per project and SHALL reopen a past session with its history when the agent supports loading sessions.

#### Scenario: Reopen after restart
- **WHEN** the user opens a session from a previous app run
- **THEN** the system loads it through ACP and the chat shows the prior history

### Requirement: Slash commands
The message input SHALL list the commands that the session offers while the user types `/` and a command name at the start of a message. Each entry SHALL show the command's name and description. The list SHALL follow the changes that the agent reports.

#### Scenario: Pick a command
- **WHEN** the user types `/comp` in an empty input and presses Enter on the `compact` entry
- **THEN** the input contains `/compact ` with the cursor at its end, and nothing is sent yet

#### Scenario: Command with input
- **WHEN** the user picks a command that the agent describes with an input hint
- **THEN** the input shows that hint until the user types the command's input

#### Scenario: Slash inside a message
- **WHEN** the user types `/` after other text
- **THEN** no command list opens

### Requirement: Attachments
The user SHALL be able to add images to a message by pasting, by dropping files on the chat, and through a file picker. The images SHALL show above the input, where each can be removed, and SHALL be sent with the message. PNG, JPEG, GIF and WebP images up to 5 MB SHALL be accepted.

#### Scenario: Paste an image
- **WHEN** the user pastes an image from the clipboard and sends the message
- **THEN** the agent receives the text and the image, and the chat shows the image in the user's message

#### Scenario: Image without text
- **WHEN** the input has an image and no text
- **THEN** the message can be sent

#### Scenario: Image during a turn
- **WHEN** the user sends a message with an image while a turn runs
- **THEN** the message is queued with its image

#### Scenario: Drop another file
- **WHEN** the user drops a file that is not an image on the chat
- **THEN** the input gets a mention of its path, and the file's content is not attached

#### Scenario: Image not accepted
- **WHEN** the user adds an image that is too large or of another format
- **THEN** it is not attached, and a message says why

#### Scenario: History with images
- **WHEN** a past session whose messages have images is opened
- **THEN** the chat shows those images in the messages they belong to

### Requirement: Command output
The chat SHALL show the output of a command that the agent runs, as the agent sends it, as plain monospaced text, without terminal control sequences, in a collapsible block that scrolls. It SHALL show the exit code when the agent reports one other than zero.

#### Scenario: Command runs
- **WHEN** a command has printed some lines and still runs
- **THEN** its block shows those lines, and adds the later ones as they arrive

#### Scenario: Command fails
- **WHEN** a command ends with exit code 2
- **THEN** its block shows its output and the exit code 2

#### Scenario: Background command
- **WHEN** the agent sends more output of a command that runs in the background
- **THEN** the block shows the new output

#### Scenario: Markup in the output
- **WHEN** a command prints text that looks like Markdown
- **THEN** the block shows the characters as they were printed

### Requirement: Context use
The chat SHALL show which share of the context window the session uses, once the agent reports it, with the token counts in a tooltip.

#### Scenario: After a turn
- **WHEN** the agent reports 50,000 used tokens of 200,000
- **THEN** the input bar shows 25%, and its tooltip shows both counts

#### Scenario: Nearly full
- **WHEN** the session uses 80% or more of its context window
- **THEN** the indicator has the warning color

### Requirement: Compaction
The chat SHALL show each compaction of the context as an entry with its state: running, done, failed or cancelled. A summary SHALL be collapsed below it when the agent sends one.

#### Scenario: Automatic compaction
- **WHEN** the agent compacts the context during a turn
- **THEN** an entry shows that the context is being compacted, and then that it was compacted

#### Scenario: Compaction fails
- **WHEN** a compaction fails
- **THEN** its entry shows the reason that the agent gave

### Requirement: Notices
The chat SHALL show the agent's notices about the session apart from the conversation, each with its severity, title and description. The user SHALL be able to dismiss a notice.

#### Scenario: MCP server unavailable
- **WHEN** the agent sends a warning notice that an MCP server is unavailable
- **THEN** the chat shows it above the input with the warning color, and not as a message from Claude

#### Scenario: Dismiss
- **WHEN** the user dismisses a notice
- **THEN** it disappears, and the conversation does not change
