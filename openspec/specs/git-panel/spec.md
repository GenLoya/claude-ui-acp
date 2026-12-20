# git-panel Specification

## Purpose

Shows the active project's Git working tree and staged changes and lets the user stage, unstage, discard and commit.

## Requirements

### Requirement: Change lists
The Git panel SHALL show the active project's working-tree changes and staged changes as two lists with counts. Each entry SHALL show status (modified, added, deleted, renamed, untracked), file name, parent directory and line counts added and removed.

#### Scenario: Agent edits a file
- **WHEN** a session modifies a file in the active project
- **THEN** the working-tree list updates within two seconds without a manual refresh

#### Scenario: Not a repository
- **WHEN** the active project is not inside a Git repository
- **THEN** the panel says so and shows no change lists

### Requirement: Stage, unstage and discard
The user SHALL be able to stage or unstage one file or all files, and discard working-tree changes to one file after confirming.

#### Scenario: Stage a file
- **WHEN** the user clicks stage on a modified file
- **THEN** it moves from the working-tree list to the staged list

#### Scenario: Discard needs confirmation
- **WHEN** the user clicks discard on a file
- **THEN** a confirmation is shown, and only on confirming is the file restored to its last committed state

#### Scenario: Discard untracked
- **WHEN** the user confirms discard on an untracked file
- **THEN** the file is deleted

### Requirement: View a diff
Clicking a change entry SHALL open a read-only diff of that file in a center tab.

#### Scenario: Open diff
- **WHEN** the user clicks a modified file in the working-tree list
- **THEN** a tab opens showing the file's diff against the index

### Requirement: Commit
The panel SHALL have a commit message box and a commit action that commits the staged changes. The action SHALL be disabled when nothing is staged or the message is empty.

#### Scenario: Commit with keyboard
- **WHEN** the user types a message and presses Ctrl+Enter (Cmd+Enter on macOS) with files staged
- **THEN** a commit is created, the message box clears, and the staged list empties

#### Scenario: Commit fails
- **WHEN** git rejects the commit (for example a failing hook)
- **THEN** the panel shows git's error output and keeps the message and staged files

### Requirement: Branch display
The panel SHALL show the current branch name, or the short commit id when HEAD is detached.

#### Scenario: Detached HEAD
- **WHEN** HEAD is detached
- **THEN** the panel shows the short commit id in place of a branch name
