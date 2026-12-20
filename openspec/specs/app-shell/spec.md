# app-shell Specification

## Purpose

Defines the main window: a left sidebar for bots and projects, a tabbed center area, a right panel for Git and files, and a status bar. Layout and open tabs persist across restarts.

## Requirements

### Requirement: Workspace layout
The app SHALL show a single main window with a left sidebar (Bots and Projects sections), a center tab area, a right panel with Git and Files tabs, and a bottom status bar.

#### Scenario: First launch
- **WHEN** the user launches the app with no saved state
- **THEN** the window shows empty Bots and Projects sections, an empty center area with a prompt to add a project, the right panel, and the status bar

#### Scenario: Toggle side panels
- **WHEN** the user toggles the left sidebar or the right panel
- **THEN** that panel hides or shows and the center area resizes to fill the space

### Requirement: Center tabs
The center area SHALL host tabs of two kinds, agent chats and files, which the user can activate, reorder and close.

#### Scenario: Close a running chat tab
- **WHEN** the user closes the tab of a chat whose session is still running
- **THEN** the tab closes and the session keeps running, still listed in the sidebar so it can be reopened

### Requirement: Persisted app state
The app SHALL save projects, bots, scheduled reminders, panel visibility, panel sizes and open tabs to a local state store, and SHALL restore them on the next launch.

#### Scenario: Restart restores layout
- **WHEN** the user quits with two file tabs and one chat tab open and relaunches
- **THEN** the same tabs reopen in the same order with the same active tab

#### Scenario: Missing file on restore
- **WHEN** a file that was open in a tab no longer exists at launch
- **THEN** that tab is dropped and the other tabs restore normally
