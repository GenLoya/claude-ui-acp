# agent-questions Specification

## Purpose

Lets Claude, and the MCP servers it uses, ask the user for input during a session through forms in the chat.

## Requirements

### Requirement: Ask the user
The system SHALL tell the agent that it supports question forms, and SHALL show each form that the agent sends inline in the chat, with its message and its fields. While a form waits, the session state SHALL be "needs you".

#### Scenario: Claude asks a question
- **WHEN** Claude asks a question with three options
- **THEN** the chat shows the question, the options with their descriptions and a field for another answer, and the session is marked as needing the user

#### Scenario: Several forms
- **WHEN** a second form arrives while one waits
- **THEN** both show, and each is answered on its own

### Requirement: Form fields
A form SHALL support text, number, whole number, yes or no, one choice and several choices. Each field SHALL show its title, description and default value. The form SHALL NOT be sent while a required field is empty or a value breaks the limits that the agent set.

#### Scenario: Several choices
- **WHEN** a field allows several choices and the user picks two of them
- **THEN** the answer contains both

#### Scenario: Required field
- **WHEN** the user sends a form whose required field is empty
- **THEN** the form stays open and marks that field

#### Scenario: Unknown field
- **WHEN** a form has a field of a type that the app does not know
- **THEN** the form names the field as not supported, and can be sent unless that field is required

### Requirement: Answer or skip
The user SHALL be able to send the answers or skip the form. After that, the chat SHALL show the answers or that the form was skipped, and the form cannot be changed.

#### Scenario: Send the answers
- **WHEN** the user picks an option and sends the form
- **THEN** the agent receives the answer, the turn goes on, and the chat shows what was answered

#### Scenario: Skip
- **WHEN** the user skips the form
- **THEN** the agent is told that the user declined, and the turn goes on

#### Scenario: Turn stopped
- **WHEN** the user stops the turn, or the session breaks, while a form waits
- **THEN** the form shows as cancelled and can no longer be answered
