# notifications Specification

## Purpose

Notifies the user when a session needs them, finishes or fails, and marks the sessions that need them.

## Requirements

### Requirement: Session event notifications
The system SHALL raise a desktop notification when a session or bot changes to needs-you, done or failed, unless its chat tab is focused and the app window is in the foreground. Clicking the notification SHALL focus the app and open that chat.

#### Scenario: Needs permission in background
- **WHEN** a session requests permission while the app window is not focused
- **THEN** a desktop notification names the project or bot and the session, and says it needs input

#### Scenario: Focused chat
- **WHEN** a turn completes in the chat the user is looking at
- **THEN** no desktop notification is raised

### Requirement: Needs-you indicators
The sidebar SHALL mark projects, sessions and bots that need the user, and the Projects header SHALL show the count of sessions needing the user. The Bots and Projects icons SHALL be marked while one of their sessions needs the user.

#### Scenario: Indicator cleared
- **WHEN** the user opens a session that was marked needs-you or done
- **THEN** its unseen marker clears

### Requirement: Notification settings
The user SHALL be able to turn session notifications on or off per event kind (needs-you, done, failed) and mute a single project or bot.

#### Scenario: Muted bot
- **WHEN** a muted bot finishes a turn
- **THEN** no desktop notification is raised but the sidebar indicator still updates
