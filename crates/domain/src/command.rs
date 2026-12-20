//! Slash commands at the start of a message.

use std::ops::Range;

/// A command or skill that the session offers.
#[derive(Clone, Debug, PartialEq)]
pub struct SlashCommand {
    /// Without the slash.
    pub name: String,
    pub description: String,
    /// What the user can type after the command.
    pub hint: Option<String>,
}

/// The command being typed before the byte offset `cursor`: its range, with the
/// slash, and the text after the slash.
pub fn at_cursor(text: &str, cursor: usize) -> Option<(Range<usize>, &str)> {
    let query = text.get(..cursor)?.strip_prefix('/')?;
    (!query.contains(char::is_whitespace)).then_some((0..cursor, query))
}

/// The text of a finished command, with a space after it.
pub fn text(command: &SlashCommand) -> String {
    format!("/{} ", command.name)
}

/// The hint of the command in `text`, while nothing follows the command.
pub fn hint<'a>(commands: &'a [SlashCommand], text: &str) -> Option<&'a str> {
    let name = text.strip_prefix('/')?.strip_suffix(' ')?;
    let command = commands.iter().find(|command| command.name == name)?;
    command.hint.as_deref().filter(|hint| !hint.is_empty())
}

/// The `limit` best matches of `query`: names that start with it, then names
/// that contain it, then descriptions that do. Equal ones keep their order.
pub fn search(commands: &[SlashCommand], query: &str, limit: usize) -> Vec<SlashCommand> {
    let query = query.to_lowercase();
    let mut matches: Vec<_> = commands
        .iter()
        .filter_map(|command| {
            let name = command.name.to_lowercase();
            let rank = if name.starts_with(&query) {
                0
            } else if name.contains(&query) {
                1
            } else if command.description.to_lowercase().contains(&query) {
                2
            } else {
                return None;
            };
            Some((rank, command))
        })
        .collect();
    matches.sort_by_key(|(rank, _)| *rank);
    matches
        .into_iter()
        .take(limit)
        .map(|(_, command)| command.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &str, description: &str, hint: Option<&str>) -> SlashCommand {
        SlashCommand {
            name: name.into(),
            description: description.into(),
            hint: hint.map(Into::into),
        }
    }

    #[test]
    fn finds_a_command_only_at_the_start() {
        assert_eq!(at_cursor("/", 1), Some((0..1, "")));
        assert_eq!(at_cursor("/comp", 3), Some((0..3, "co")));
        assert_eq!(at_cursor("/compact now", 12), None);
        assert_eq!(at_cursor("see /comp", 9), None);
        assert_eq!(at_cursor("a\n/comp", 7), None);
        assert_eq!(at_cursor("/comp", 0), None);
    }

    #[test]
    fn ranks_names_above_descriptions() {
        let commands = [
            command("help", "Review the manual", None),
            command("code-review", "Finds bugs", None),
            command("review", "Reviews a pull request", None),
            command("cost", "Shows tokens", None),
        ];
        let names = |query, limit| -> Vec<_> {
            let found = search(&commands, query, limit);
            found.into_iter().map(|command| command.name).collect()
        };
        assert_eq!(names("Rev", 9), ["review", "code-review", "help"]);
        assert_eq!(names("", 2), ["help", "code-review"]);
        assert!(names("zzz", 9).is_empty());
    }

    #[test]
    fn hints_until_the_input_is_typed() {
        let commands = [
            command("compact", "", Some("instructions")),
            command("clear", "", None),
        ];
        assert_eq!(hint(&commands, "/compact "), Some("instructions"));
        assert_eq!(hint(&commands, "/compact x"), None);
        assert_eq!(hint(&commands, "/compact"), None);
        assert_eq!(hint(&commands, "/clear "), None);
        assert_eq!(text(&commands[0]), "/compact ");
    }
}
