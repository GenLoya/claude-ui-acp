//! `@` mentions of files in a message.

use std::{cmp::Reverse, ops::Range};

/// The mention being typed before the byte offset `cursor`: its range, with the
/// `@`, and the text after the `@`.
pub fn at_cursor(text: &str, cursor: usize) -> Option<(Range<usize>, &str)> {
    let before = text.get(..cursor)?;
    let start = before.rfind('@')?;
    let query = &before[start + 1..];
    // `@` inside a word is something else, such as a mail address.
    let starts_word = before[..start]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace);
    (starts_word && !query.contains(char::is_whitespace)).then_some((start..cursor, query))
}

/// The text of a finished mention, with a space after it.
pub fn text(path: &str) -> String {
    if path.contains(char::is_whitespace) {
        format!("@\"{path}\" ")
    } else {
        format!("@{path} ")
    }
}

/// The `limit` best matches of `query` in `files`, whose paths use `/`.
pub fn search(files: &[String], query: &str, limit: usize) -> Vec<String> {
    let query = query.to_lowercase();
    let mut matches: Vec<_> = files
        .iter()
        .filter_map(|path| {
            Some((
                Reverse(score(&path.to_lowercase(), &query)?),
                path.len(),
                path,
            ))
        })
        .collect();
    matches.sort_unstable();
    matches
        .into_iter()
        .take(limit)
        .map(|(_, _, path)| path.clone())
        .collect()
}

/// Higher is better. `None` is no match.
fn score(path: &str, query: &str) -> Option<u8> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if name.starts_with(query) {
        Some(3)
    } else if name.contains(query) {
        Some(2)
    } else if path.contains(query) {
        Some(1)
    } else {
        let mut letters = path.chars();
        query
            .chars()
            .all(|wanted| letters.any(|letter| letter == wanted))
            .then_some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_mention_at_the_cursor() {
        assert_eq!(at_cursor("see @src/ma", 11), Some((4..11, "src/ma")));
        assert_eq!(at_cursor("@", 1), Some((0..1, "")));
        assert_eq!(at_cursor("ñ\n@ñ x", 6), Some((3..6, "ñ")));
        assert_eq!(at_cursor("see @a b", 8), None);
        assert_eq!(at_cursor("me@mail", 7), None);
        assert_eq!(at_cursor("@a", 0), None);
    }

    #[test]
    fn ranks_names_above_paths_above_scattered_letters() {
        let files = [
            "main/z.rs",
            "src/domain.rs",
            "src/main.rs",
            "m/a/i/n.rs",
            "b.txt",
        ];
        let files = files.map(String::from);
        let found = search(&files, "Main", 10);
        assert_eq!(
            found,
            ["src/main.rs", "src/domain.rs", "main/z.rs", "m/a/i/n.rs"]
        );
        assert_eq!(search(&files, "", 2), ["b.txt", "main/z.rs"]);
    }

    #[test]
    fn quotes_paths_with_spaces() {
        assert_eq!(text("a/b.rs"), "@a/b.rs ");
        assert_eq!(text("a b.rs"), "@\"a b.rs\" ");
    }
}
