# Spec Delta

## ADDED Requirements

### Requirement: Slash commands
The message input SHALL list the commands that the session offers while the user types `/` and a command name at the start of a message. Each entry SHALL show the command's name and description. The list SHALL follow the changes that the agent reports.

#### Scenario: Pick a command
- **WHEN** the user types `/comp` in an empty input and presses Enter on the `compact` entry
- **THEN** the input contains `/compact ` with the cursor at its end, and nothing is sent yet

#### Scenario: Command with input
- **WHEN** the user picks a command that the agent describes with an input hint
- **THEN** the input shows that hint until the user types the command's input

#### Scenario: Slash inside a message
- **WHEN** the user types `/` after other text
- **THEN** no command list opens

### Requirement: Attachments
The user SHALL be able to add images to a message by pasting, by dropping files on the chat, and through a file picker. The images SHALL show above the input, where each can be removed, and SHALL be sent with the message. PNG, JPEG, GIF and WebP images up to 5 MB SHALL be accepted.

#### Scenario: Paste an image
- **WHEN** the user pastes an image from the clipboard and sends the message
- **THEN** the agent receives the text and the image, and the chat shows the image in the user's message

#### Scenario: Image without text
- **WHEN** the input has an image and no text
- **THEN** the message can be sent

#### Scenario: Image during a turn
- **WHEN** the user sends a message with an image while a turn runs
- **THEN** the message is queued with its image

#### Scenario: Drop another file
- **WHEN** the user drops a file that is not an image on the chat
- **THEN** the input gets a mention of its path, and the file's content is not attached

#### Scenario: Image not accepted
- **WHEN** the user adds an image that is too large or of another format
- **THEN** it is not attached, and a message says why

#### Scenario: History with images
- **WHEN** a past session whose messages have images is opened
- **THEN** the chat shows those images in the messages they belong to

### Requirement: Command output
The chat SHALL show the output of a command that the agent runs, as the agent sends it, as plain monospaced text, without terminal control sequences, in a collapsible block that scrolls. It SHALL show the exit code when the agent reports one other than zero.

#### Scenario: Command runs
- **WHEN** a command has printed some lines and still runs
- **THEN** its block shows those lines, and adds the later ones as they arrive

#### Scenario: Command fails
- **WHEN** a command ends with exit code 2
- **THEN** its block shows its output and the exit code 2

#### Scenario: Background command
- **WHEN** the agent sends more output of a command that runs in the background
- **THEN** the block shows the new output

#### Scenario: Markup in the output
- **WHEN** a command prints text that looks like Markdown
- **THEN** the block shows the characters as they were printed

### Requirement: Context use
The chat SHALL show which share of the context window the session uses, once the agent reports it, with the token counts in a tooltip.

#### Scenario: After a turn
- **WHEN** the agent reports 50,000 used tokens of 200,000
- **THEN** the input bar shows 25%, and its tooltip shows both counts

#### Scenario: Nearly full
- **WHEN** the session uses 80% or more of its context window
- **THEN** the indicator has the warning color

### Requirement: Compaction
The chat SHALL show each compaction of the context as an entry with its state: running, done, failed or cancelled. A summary SHALL be collapsed below it when the agent sends one.

#### Scenario: Automatic compaction
- **WHEN** the agent compacts the context during a turn
- **THEN** an entry shows that the context is being compacted, and then that it was compacted

#### Scenario: Compaction fails
- **WHEN** a compaction fails
- **THEN** its entry shows the reason that the agent gave

### Requirement: Notices
The chat SHALL show the agent's notices about the session apart from the conversation, each with its severity, title and description. The user SHALL be able to dismiss a notice.

#### Scenario: MCP server unavailable
- **WHEN** the agent sends a warning notice that an MCP server is unavailable
- **THEN** the chat shows it above the input with the warning color, and not as a message from Claude

#### Scenario: Dismiss
- **WHEN** the user dismisses a notice
- **THEN** it disappears, and the conversation does not change
