# app-shell Specification

## Purpose

Defines the main window: bars of icons at both edges, a left sidebar for bots, projects and reminders, a tabbed center area, a right panel for Git, files and subagents, and a status bar. Layout and open tabs persist across restarts.

## Requirements

### Requirement: Workspace layout
The app SHALL show a single main window with, from left to right: a bar of icons, a left sidebar, a center tab area, a right panel and another bar of icons. A status bar SHALL span the full width below them.

The left icons SHALL be Bots, Projects and Reminders, with Settings at the bottom. The right icons SHALL be Git, Files and Subagents. Each side panel SHALL show one section at a time.

#### Scenario: First launch
- **WHEN** the user launches the app with no saved state
- **THEN** the window shows both bars of icons, the empty Projects section, an empty center area with a prompt to add a project, the right panel, and the status bar

#### Scenario: Choose a section
- **WHEN** the user clicks an icon whose section is not showing
- **THEN** its side panel shows that section, and opens if it was hidden

#### Scenario: Hide a panel from its icon
- **WHEN** the user clicks the icon of the section that is showing
- **THEN** its side panel hides

#### Scenario: Toggle side panels
- **WHEN** the user toggles the left sidebar or the right panel
- **THEN** that panel hides or shows and the center area resizes to fill the space

### Requirement: Tabs of each section
The Bots and Projects sections SHALL each have their own tabs, active tab and selected bot or project. Choosing one of these sections SHALL show the center area and the right panel as they were in it. The Reminders section SHALL leave them as they are.

#### Scenario: Switch between sections
- **WHEN** the user has a bot's chat open, chooses Projects, and then chooses Bots again
- **THEN** Projects shows its own tabs, and Bots shows the bot's chat again

#### Scenario: Section without tabs
- **WHEN** the user chooses a section that has no open tab
- **THEN** the center area shows no tab, and the tabs of the other section stay open in it

#### Scenario: Open from elsewhere
- **WHEN** the user clicks the notification of a chat that belongs to the other section
- **THEN** that section shows with the chat active

### Requirement: Settings section
The Settings icon SHALL show the settings like a section: the sidebar lists their pages, and the center area shows the chosen page in place of the tabs. The right panel and its icons SHALL be hidden meanwhile. Each change SHALL apply at once. Choosing another section SHALL show its tabs as they were.

#### Scenario: Look at the settings and go back
- **WHEN** the user has a chat open, chooses Settings, and then chooses Projects
- **THEN** the chat and the right panel show again, and its session was not interrupted

#### Scenario: Change a setting
- **WHEN** the user turns off a kind of notification
- **THEN** it is saved without another step

#### Scenario: Open a file from the settings
- **WHEN** the user opens a file with quick open while the settings show
- **THEN** the section from before shows, with the file in a tab

### Requirement: Center tabs
The center area SHALL host tabs of two kinds, agent chats and files, which the user can activate, reorder and close.

#### Scenario: Close a running chat tab
- **WHEN** the user closes the tab of a chat whose session is still running
- **THEN** the tab closes and the session keeps running, still listed in the sidebar so it can be reopened

### Requirement: Persisted app state
The app SHALL save projects, bots, scheduled reminders, panel visibility, sections and sizes, and the open tabs of each section to a local state store, and SHALL restore them on the next launch.

#### Scenario: Restart restores layout
- **WHEN** the user quits with two file tabs and one chat tab open and relaunches
- **THEN** the same tabs reopen in the same order with the same active tab

#### Scenario: Missing file on restore
- **WHEN** a file that was open in a tab no longer exists at launch
- **THEN** that tab is dropped and the other tabs restore normally
