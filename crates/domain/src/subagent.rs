//! Subagent definition files: YAML frontmatter, then the prompt in Markdown.

use serde_yaml::{Mapping, Value};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Definition {
    pub name: String,
    pub description: String,
    /// Comma-separated. `None` gives the subagent every tool.
    pub tools: Option<String>,
    pub model: Option<String>,
    pub prompt: String,
    /// The whole frontmatter as read, so that writing keeps what the app does not know.
    frontmatter: Mapping,
}

const FENCE: &str = "---";

impl Definition {
    /// The error is a reason to show the user.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text
            .strip_prefix('\u{feff}')
            .unwrap_or(text)
            .replace("\r\n", "\n");
        let rest = text
            .strip_prefix("---\n")
            .ok_or("The file does not start with frontmatter")?;
        // An empty frontmatter ends at once.
        let (yaml, prompt) = rest
            .strip_prefix(FENCE)
            .map(|prompt| ("", prompt))
            .or_else(|| rest.split_once("\n---"))
            .filter(|(_, prompt)| prompt.is_empty() || prompt.starts_with('\n'))
            .ok_or("The frontmatter has no closing ---")?;
        let frontmatter: Mapping = match serde_yaml::from_str(yaml) {
            Ok(Value::Mapping(mapping)) => mapping,
            Ok(Value::Null) => Mapping::new(),
            Ok(_) => return Err("The frontmatter is not a list of fields".into()),
            Err(error) => return Err(format!("The frontmatter is not valid YAML: {error}")),
        };
        let field = |key: &str| match frontmatter.get(key)? {
            Value::String(text) => Some(text.trim().to_owned()).filter(|text| !text.is_empty()),
            Value::Sequence(items) => Some(
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            _ => None,
        };
        Ok(Self {
            name: field("name").ok_or("The frontmatter has no name")?,
            description: field("description").ok_or("The frontmatter has no description")?,
            tools: field("tools"),
            model: field("model"),
            prompt: prompt.trim_matches('\n').to_owned(),
            frontmatter,
        })
    }

    pub fn to_text(&self) -> String {
        let mut frontmatter = self.frontmatter.clone();
        let mut set = |key: &str, value: Option<&str>| {
            match value.map(str::trim).filter(|value| !value.is_empty()) {
                // A list that says the same stays a list.
                Some(value) if self.unchanged(key, value) => {}
                Some(value) => {
                    frontmatter.insert(key.into(), value.into());
                }
                None => {
                    frontmatter.shift_remove(key);
                }
            }
        };
        set("name", Some(&self.name));
        set("description", Some(&self.description));
        set("tools", self.tools.as_deref());
        set("model", self.model.as_deref());
        let yaml = serde_yaml::to_string(&frontmatter).expect("a mapping of plain values is YAML");
        format!(
            "{FENCE}\n{yaml}{FENCE}\n\n{}\n",
            self.prompt.trim_matches('\n')
        )
    }

    fn unchanged(&self, key: &str, value: &str) -> bool {
        let Some(Value::Sequence(items)) = self.frontmatter.get(key) else {
            return false;
        };
        items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ")
            == value
    }

    /// Why the definition cannot be saved, if it cannot.
    pub fn problem(&self) -> Option<&'static str> {
        let name = self.name.trim();
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if name.is_empty() || !name.chars().all(allowed) {
            // It is also the file name.
            Some("The name can only have letters, digits, - and _")
        } else if self.description.trim().is_empty() {
            Some("Describe when Claude should use the subagent")
        } else {
            None
        }
    }

    pub fn file_name(&self) -> String {
        format!("{}.md", self.name.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "---\nname: reviewer\ncolor: blue\ndescription: 'Use it: after edits'\ntools:\n- Read\n- Grep\nhooks:\n  Stop: []\n---\n\n# Role\n\n---\nReview.\n";

    #[test]
    fn round_trips_with_unknown_fields() {
        let definition = Definition::parse(FILE).unwrap();
        assert_eq!(definition.name, "reviewer");
        assert_eq!(definition.description, "Use it: after edits");
        assert_eq!(definition.tools.as_deref(), Some("Read, Grep"));
        assert_eq!(definition.model, None);
        assert_eq!(definition.prompt, "# Role\n\n---\nReview.");
        assert_eq!(definition.to_text(), FILE);
        assert_eq!(
            Definition::parse(&FILE.replace('\n', "\r\n")).unwrap(),
            definition
        );
    }

    #[test]
    fn edits_change_only_their_fields() {
        let mut definition = Definition::parse(FILE).unwrap();
        definition.tools = None;
        definition.model = Some("haiku".into());
        definition.prompt = "Short.".into();
        let text = definition.to_text();
        assert!(
            text.contains("color: blue") && text.contains("Stop: []") && !text.contains("Grep")
        );
        let again = Definition::parse(&text).unwrap();
        assert_eq!((again.tools, again.model.as_deref()), (None, Some("haiku")));
        assert_eq!(again.prompt, "Short.");
    }

    #[test]
    fn says_what_is_wrong_with_a_file() {
        for (text, reason) in [
            ("# No frontmatter", "does not start with"),
            ("---\nname: a\n", "no closing"),
            ("---\nname: [a\n---\n", "not valid YAML"),
            ("---\n- a\n---\n", "not a list of fields"),
            ("---\ndescription: d\n---\n", "no name"),
            ("---\nname: a\n---\n", "no description"),
            ("---\n---\n", "no name"),
        ] {
            let error = Definition::parse(text).unwrap_err();
            assert!(error.contains(reason), "{text:?}: {error}");
        }
    }

    #[test]
    fn a_name_is_a_safe_file_name() {
        let named = |name: &str| Definition {
            name: name.into(),
            description: "d".into(),
            ..Default::default()
        };
        assert_eq!(named("code-reviewer").problem(), None);
        assert_eq!(named("code-reviewer").file_name(), "code-reviewer.md");
        for name in ["", "../x", "a b", "a/b", "a."] {
            assert!(named(name).problem().is_some(), "{name}");
        }
    }
}
