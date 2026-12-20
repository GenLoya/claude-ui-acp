//! The output of a command.

/// Older output beyond this is dropped.
pub const MAX_OUTPUT_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    text: String,
    /// The end of the last piece, when it stops inside a control sequence.
    unfinished: String,
    /// `None` until the command ends, or when the agent does not know it.
    pub exit_code: Option<i32>,
}

impl Output {
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Adds a piece of output without its control sequences.
    pub fn push(&mut self, piece: &str) {
        let piece = std::mem::take(&mut self.unfinished) + piece;
        self.unfinished = plain(&piece, &mut self.text).to_owned();
        let excess = self.text.len().saturating_sub(MAX_OUTPUT_BYTES);
        if excess > 0 {
            let cut = self.text.ceil_char_boundary(excess);
            // Start at a whole line if there is one.
            let line = self.text[cut..].find('\n').map_or(0, |end| end + 1);
            self.text.drain(..cut + line);
        }
    }
}

/// Appends `input` without control sequences, and returns an unfinished one.
fn plain<'a>(input: &'a str, output: &mut String) -> &'a str {
    let mut rest = input;
    while let Some(index) = rest.find(|c: char| c.is_control() && c != '\n' && c != '\t') {
        output.push_str(&rest[..index]);
        let control = &rest[index..];
        if let Some(sequence) = control.strip_prefix('\x1b') {
            match sequence_end(sequence) {
                Some(end) => rest = &sequence[end..],
                None => return control,
            }
        } else if let Some(after) = control.strip_prefix('\r') {
            // A line that a progress bar writes again. `\r\n` is a line end, and
            // the next piece can still bring the `\n`.
            if after.is_empty() {
                return control;
            }
            if !after.starts_with('\n') {
                output.truncate(output.rfind('\n').map_or(0, |end| end + 1));
            }
            rest = after;
        } else {
            let width = control.chars().next().map_or(0, char::len_utf8);
            rest = &control[width..];
        }
    }
    output.push_str(rest);
    ""
}

/// Where the sequence after an escape character ends. `None` if it goes on.
fn sequence_end(sequence: &str) -> Option<usize> {
    let mut chars = sequence.char_indices();
    match chars.next()?.1 {
        // Colors and cursor moves end with a letter or a symbol after `?`.
        '[' => chars
            .find(|(_, c)| ('\x40'..='\x7e').contains(c))
            .map(|(index, c)| index + c.len_utf8()),
        // Titles and links end with a bell or an escape and a backslash.
        ']' | 'P' | '_' | '^' => {
            let bell = sequence.find('\x07').map(|index| index + 1);
            let string_end = sequence.find("\x1b\\").map(|index| index + 2);
            bell.into_iter().chain(string_end).min()
        }
        '(' | ')' => chars.next().map(|(index, c)| index + c.len_utf8()),
        c => Some(c.len_utf8()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(pieces: &[&str]) -> String {
        let mut output = Output::default();
        for piece in pieces {
            output.push(piece);
        }
        output.text
    }

    #[test]
    fn removes_control_sequences_also_across_pieces() {
        assert_eq!(shown(&["\x1b[1;31merror\x1b[0m: ñ\n"]), "error: ñ\n");
        assert_eq!(shown(&["a\x1b[3", "1mb\x1b", "[0mc"]), "abc");
        assert_eq!(shown(&["\x1b]8;;http://a\x1b\\link\x1b]8;;\x07!"]), "link!");
        assert_eq!(shown(&["\x1b(Bx\x07\x08y\tz"]), "xy\tz");
    }

    #[test]
    fn a_line_written_again_replaces_itself() {
        assert_eq!(shown(&["start\n10%\r50%\r100%\ndone"]), "start\n100%\ndone");
        assert_eq!(shown(&["a\r\nb\r", "\nc"]), "a\nb\nc");
    }

    #[test]
    fn keeps_the_end_of_long_output() {
        let line = format!("{}\n", "ñ".repeat(50));
        let long = line.repeat(MAX_OUTPUT_BYTES / line.len() + 10);
        let text = shown(&[&long, "last"]);
        assert!(text.len() <= MAX_OUTPUT_BYTES && text.ends_with("last"));
        assert!(text.starts_with('ñ') && text.lines().next() == line.lines().next());
        // One line that is too long is cut inside.
        let text = shown(&[&"x".repeat(MAX_OUTPUT_BYTES + 5)]);
        assert_eq!(text.len(), MAX_OUTPUT_BYTES);
    }
}
