# subagents Specification

## Purpose

Lets the user manage Claude Code subagent definitions (user and project scope) and see the subagents running inside a session.

## Requirements

### Requirement: List subagent definitions
The system SHALL list subagent definitions from the user scope (`~/.claude/agents/*.md`) and from the active project's scope (`<project>/.claude/agents/*.md`), showing name, description, scope and model.

#### Scenario: Both scopes
- **WHEN** the user opens the Subagents view with a project active
- **THEN** user-scope and project-scope definitions are listed, grouped by scope

#### Scenario: Malformed file
- **WHEN** a definition file has invalid or missing frontmatter
- **THEN** it is listed with an error marker and the reason, and opening it shows the raw file in an editor tab

### Requirement: Create, edit and delete definitions
The user SHALL be able to create a definition in a chosen scope with name, description, tools, model and prompt body, edit any of these, and delete a definition. Files SHALL be written as Markdown with YAML frontmatter in the format Claude Code reads.

#### Scenario: Create in project scope
- **WHEN** the user creates subagent "reviewer" in project scope
- **THEN** `<project>/.claude/agents/reviewer.md` is written with that frontmatter and body, and it appears in the list

#### Scenario: Name clash
- **WHEN** the user creates a definition whose file already exists in that scope
- **THEN** the save is refused and the existing file is not overwritten

#### Scenario: Delete
- **WHEN** the user deletes a definition and confirms
- **THEN** the file is removed and the list updates

#### Scenario: External change
- **WHEN** a definition file changes on disk outside the app
- **THEN** the list reflects the change without a restart

### Requirement: Running subagents in a session
The chat SHALL show each subagent the agent launches as a nested, collapsible block with its type, description, state (running, done, failed) and its tool activity. The session SHALL show a count of running subagents.

#### Scenario: Subagent launched
- **WHEN** the agent launches a subagent during a turn
- **THEN** a nested block appears with state running, and the tab shows the running-subagent count

#### Scenario: Subagent finishes
- **WHEN** the subagent completes
- **THEN** its block shows done with its final result collapsed, and the count decreases
