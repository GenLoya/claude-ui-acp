# bots Specification

## Purpose

Defines bots: named, persistent Claude Code agents with a working folder, a role prompt and a model, each with its own chat that survives restarts. Automations are out of scope.

## Requirements

### Requirement: Define a bot
The user SHALL be able to create, edit and delete a bot with a name, a working folder, a role prompt, an optional model, and an optional avatar color or emoji.

#### Scenario: Create a bot
- **WHEN** the user creates a bot named "Release notes" with a folder and role prompt
- **THEN** it appears in the Bots section with its name and a role excerpt, and is persisted

#### Scenario: Invalid folder
- **WHEN** the user saves a bot whose folder does not exist
- **THEN** the save is refused with a message naming the folder

#### Scenario: Delete a bot
- **WHEN** the user deletes a bot and confirms
- **THEN** the bot is removed from the sidebar and store, any running session of it is stopped, and no files in its folder are deleted

### Requirement: Bot chat
Each bot SHALL have one primary chat whose session starts in the bot's folder with the bot's role prompt applied as system prompt context and its model selected.

#### Scenario: Open a bot
- **WHEN** the user clicks a bot
- **THEN** its chat tab opens, resuming the bot's last session if one exists, otherwise starting a new one

#### Scenario: Role is applied
- **WHEN** a new bot session starts
- **THEN** the role prompt is passed to the agent as appended system prompt for that session, not as a visible user message

### Requirement: Bot status in the sidebar
Each bot item SHALL show its session state indicator, last-activity time and a one-line summary of the latest agent message.

#### Scenario: Bot waiting for permission
- **WHEN** a bot's session requests a permission
- **THEN** the bot item shows the needs-you indicator

### Requirement: Restart a bot chat
The user SHALL be able to start a fresh session for a bot, which becomes the bot's primary chat. Older sessions SHALL remain listed under the bot.

#### Scenario: New conversation
- **WHEN** the user chooses "New chat" on a bot
- **THEN** a new session starts with the bot's settings and the bot opens it from then on
