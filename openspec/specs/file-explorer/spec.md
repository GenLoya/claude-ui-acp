# file-explorer Specification

## Purpose

Shows the active project's files as a tree in the right panel so the user can find and open files.

## Requirements

### Requirement: Project file tree
The Files section SHALL show the active project's folder as a lazily expanded tree, folders first then files, each sorted by name. Entries matched by the project's `.gitignore` and the `.git` folder SHALL be hidden by default.

#### Scenario: Expand a folder
- **WHEN** the user expands a folder
- **THEN** its direct children are read and shown

#### Scenario: Show ignored files
- **WHEN** the user turns on "show ignored"
- **THEN** ignored entries appear, dimmed

### Requirement: Live updates
The tree SHALL reflect files created, deleted or renamed on disk in expanded folders without a manual refresh, and SHALL offer a manual refresh.

#### Scenario: Agent creates a file
- **WHEN** a session creates a file in an expanded folder
- **THEN** the file appears in the tree within two seconds

### Requirement: Open and reveal
Clicking a file SHALL open it in a file tab. The user SHALL be able to reveal the focused file tab in the tree and to reveal an entry in the OS file manager.

#### Scenario: Open file
- **WHEN** the user clicks a file in the tree
- **THEN** it opens in a file tab, or the existing tab for it is focused

#### Scenario: Reveal active file
- **WHEN** the user runs "Reveal in tree" on a file tab
- **THEN** the tree expands to that file and selects it

### Requirement: Quick open
The app SHALL offer a fuzzy file finder over the active project's non-ignored files.

#### Scenario: Fuzzy find
- **WHEN** the user opens quick open and types "notpy"
- **THEN** files like `src/notes.py` are listed, and pressing Enter opens the selected one
