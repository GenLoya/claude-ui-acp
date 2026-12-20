# projects Specification

## Purpose

Lets the user register local folders as projects and see and start the Claude Code sessions of each project from the sidebar.

## Requirements

### Requirement: Add and remove projects
The user SHALL be able to add a local folder as a project through a folder picker, and remove a project without deleting any files.

#### Scenario: Add a folder
- **WHEN** the user picks a folder through "Add project"
- **THEN** the project appears in the Projects section, named after the folder, and is persisted

#### Scenario: Add a duplicate
- **WHEN** the user adds a folder that is already a project
- **THEN** no duplicate is created and the existing project is selected

#### Scenario: Remove
- **WHEN** the user removes a project
- **THEN** it leaves the sidebar and the persisted list, and the folder and its Claude Code history on disk are untouched

### Requirement: Project sessions in the sidebar
Each project item SHALL expand to list its sessions with title, state indicator and last-activity time, and SHALL offer an action to start a new session.

#### Scenario: Select a session
- **WHEN** the user clicks a session under a project
- **THEN** its chat tab opens or is focused, and the right panel switches to that project

### Requirement: Active project
The project of the focused tab SHALL be the active project. The Git panel and the file explorer SHALL show the active project.

#### Scenario: Switch tabs across projects
- **WHEN** the user focuses a tab that belongs to a different project
- **THEN** the Git panel and the file explorer switch to that project

#### Scenario: Folder missing
- **WHEN** a project's folder no longer exists
- **THEN** the project shows a missing-folder warning and offers to remove it
