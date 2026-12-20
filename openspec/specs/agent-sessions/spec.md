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
