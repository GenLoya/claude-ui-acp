# session-management Specification

## Purpose

Lets the user rename, delete and fork the sessions of a project or bot, and continue a session whose connection broke.

## Requirements

### Requirement: Rename a session
The user SHALL be able to rename any listed session that has a message. The new title SHALL be stored by Claude Code, so that it also shows there.

#### Scenario: Rename a past session
- **WHEN** the user renames a session that is not open
- **THEN** the sidebar shows the new title, and it is still there after a restart

#### Scenario: Rename an open session
- **WHEN** the user renames a session whose chat is open
- **THEN** its tab and the sidebar show the new title, and the running turn is not interrupted

#### Scenario: Empty title
- **WHEN** the user confirms an empty title
- **THEN** it is refused and the old title stays

### Requirement: Delete a session
The user SHALL be able to delete any listed session that has a message, after confirming that its history is removed for good.

#### Scenario: Delete an open session
- **WHEN** the user confirms the deletion of a session that is open or running
- **THEN** the session stops, its tab closes, and it leaves the sidebar

#### Scenario: Deletion fails
- **WHEN** Claude Code cannot delete the session
- **THEN** it stays in the sidebar, and a message shows the reason

#### Scenario: Current chat of a bot
- **WHEN** the user deletes the chat that a bot opens
- **THEN** opening the bot starts a new chat

### Requirement: Fork a session
The user SHALL be able to fork a listed session that has a message and is not working. The fork SHALL be a new session of the same project or bot that starts with the history of the original, and the original SHALL not change.

#### Scenario: Fork
- **WHEN** the user forks a session
- **THEN** a new chat tab opens with the same history, and a message sent there does not appear in the original

#### Scenario: Fork a bot's chat
- **WHEN** the user forks a chat of a bot
- **THEN** the fork keeps the bot's role and becomes the chat that the bot opens, and the original stays listed under the bot

#### Scenario: Working session
- **WHEN** a session is working or needs the user
- **THEN** its fork action is disabled

### Requirement: Reconnect a session
When a session that had opened breaks, trying again SHALL continue the same session and keep the chat that is on screen.

#### Scenario: Adapter crash
- **WHEN** the adapter of a session with messages exits and the user chooses "Try again"
- **THEN** the chat keeps its messages, each shown once, and the next message continues the conversation

#### Scenario: The session is gone
- **WHEN** Claude Code no longer has the session
- **THEN** the chat stays visible and shows the reason
