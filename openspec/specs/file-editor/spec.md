# file-editor Specification

## Purpose

Opens files in center tabs using the GPUI code editor from `gpui-component` for viewing and editing with syntax highlighting, without any language-server features.

## Requirements

### Requirement: Open files in editor tabs
The system SHALL open text files in a file tab backed by the code editor, showing line numbers and syntax highlighting based on the file extension.

#### Scenario: Open a Rust file
- **WHEN** the user opens `main.rs`
- **THEN** a file tab shows its content with Rust syntax highlighting

#### Scenario: Unknown file type
- **WHEN** the user opens a file whose language is not recognized
- **THEN** it opens as plain text

#### Scenario: Binary or very large file
- **WHEN** the user opens a binary file or a file larger than the size limit
- **THEN** the tab shows a notice instead of the content and offers to open it in the OS default app

### Requirement: Edit and save
The user SHALL be able to edit a file and save it. The tab SHALL show an unsaved marker while the buffer has unsaved changes.

#### Scenario: Save
- **WHEN** the user edits a file and presses Ctrl+S (Cmd+S on macOS)
- **THEN** the file is written and the unsaved marker clears

#### Scenario: Close with unsaved changes
- **WHEN** the user closes a tab with unsaved changes
- **THEN** the app asks to save, discard or cancel

### Requirement: External changes
The editor SHALL reload a clean buffer when its file changes on disk, and SHALL warn without overwriting when a buffer with unsaved changes has its file changed on disk.

#### Scenario: Agent edits an open clean file
- **WHEN** a session edits a file that is open with no unsaved changes
- **THEN** the tab shows the new content

#### Scenario: Conflict
- **WHEN** a session edits a file that is open with unsaved changes
- **THEN** the tab shows a conflict banner offering to reload or keep the user's version

### Requirement: Basic editing features
The editor SHALL support find and replace in the file and undo/redo. It SHALL NOT start language servers or offer completions, diagnostics, hover or go-to-definition.

#### Scenario: Find in file
- **WHEN** the user presses Ctrl+F (Cmd+F on macOS) in a file tab and types a query
- **THEN** matches are highlighted and the user can step through them

#### Scenario: No language server
- **WHEN** a file of a language that commonly has a language server, such as Rust or TypeScript, is opened
- **THEN** no language-server process is started
