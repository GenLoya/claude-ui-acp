# usage-limits Specification

## Purpose

Shows the user's Claude usage-limit windows (5-hour, weekly and per-model weekly) with reset countdowns in the status bar, using what the ACP adapter reports.

## Requirements

### Requirement: Collect usage windows
The system SHALL read usage-limit windows from the ACP adapter, querying quota status after connecting and applying every quota status update the adapter pushes. Each window SHALL have its usage percent and reset time.

#### Scenario: Initial read
- **WHEN** the first adapter connection finishes initialization
- **THEN** the system requests quota status and stores any windows it returns

#### Scenario: Update pushed
- **WHEN** the adapter pushes a quota status update
- **THEN** the stored windows are replaced and the status bar re-renders

### Requirement: Status bar display
The status bar SHALL show each known window as a label, a small meter, the used percent and the time until reset (for example "5h 34% 2h 59m", "7d 12% 5d 12h"). The meter SHALL change color when a window is at a warning level or exhausted.

#### Scenario: Countdown advances
- **WHEN** a minute passes
- **THEN** each reset countdown updates without a new read

#### Scenario: Window exhausted
- **WHEN** a window is rejected (limit reached)
- **THEN** its meter shows the exhausted color and hovering it shows the exact reset time

#### Scenario: Reset time passes
- **WHEN** a window's reset time passes
- **THEN** the window is shown as unknown until the next read

### Requirement: No data available
When the adapter reports no windows (for example API-key logins or before any read), the status bar SHALL show a neutral "limits unavailable" item instead of meters.

#### Scenario: API key login
- **WHEN** quota status returns no windows
- **THEN** the status bar shows "limits unavailable" with a tooltip explaining that limits come from a claude.ai subscription login

### Requirement: Manual refresh
The status bar SHALL offer a refresh action that requests quota status again.

#### Scenario: Refresh
- **WHEN** the user clicks the refresh icon
- **THEN** the system requests quota status and updates the display
