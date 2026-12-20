//! Forms in which the agent asks the user for input.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate};
use regex::Regex;

#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub id: String,
    pub message: String,
    pub fields: Vec<Field>,
    pub answer: FormAnswer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub key: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub required: bool,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text {
        default: Option<String>,
        /// In characters.
        min_length: Option<usize>,
        max_length: Option<usize>,
        pattern: Option<String>,
        format: Option<Format>,
    },
    Number {
        default: Option<f64>,
        min: Option<f64>,
        max: Option<f64>,
        whole: bool,
    },
    Bool {
        default: Option<bool>,
    },
    One {
        choices: Vec<FormChoice>,
        default: Option<String>,
    },
    Many {
        choices: Vec<FormChoice>,
        default: Vec<String>,
        min: Option<usize>,
        max: Option<usize>,
    },
    /// A type that this version does not know.
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Email,
    Uri,
    Date,
    DateTime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormChoice {
    pub value: String,
    pub title: String,
    pub description: Option<String>,
}

/// What the user put in a field.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// Of a text or number field.
    Text(String),
    Bool(Option<bool>),
    /// The values of the picked choices.
    Picks(Vec<String>),
}

/// A checked value, as the agent expects it.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Number(f64),
    Whole(i64),
    Bool(bool),
    Many(Vec<String>),
}

pub type Values = BTreeMap<String, Value>;

#[derive(Clone, Debug, PartialEq)]
pub enum FormAnswer {
    Waiting,
    Sent(Values),
    Skipped,
    Cancelled,
}

impl Field {
    /// The title, or else the key.
    pub fn label(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.key)
    }

    /// What the field starts with.
    pub fn initial(&self) -> Input {
        match &self.kind {
            Kind::Text { default, .. } => Input::Text(default.clone().unwrap_or_default()),
            Kind::Number { default, .. } => {
                Input::Text(default.map(|number| number.to_string()).unwrap_or_default())
            }
            Kind::Bool { default } => Input::Bool(*default),
            Kind::One { default, .. } => Input::Picks(default.iter().cloned().collect()),
            Kind::Many { default, .. } => Input::Picks(default.clone()),
            Kind::Unsupported => Input::Text(String::new()),
        }
    }

    /// The value to send, or `None` for an empty optional field. The error says
    /// what the user has to change.
    pub fn check(&self, input: &Input) -> Result<Option<Value>, String> {
        let value = match (&self.kind, input) {
            (Kind::Unsupported, _) if self.required => {
                return Err("This app does not support this field".into());
            }
            (Kind::Text { .. }, Input::Text(text)) if !text.trim().is_empty() => {
                self.check_text(text)?;
                Some(Value::Text(text.clone()))
            }
            (Kind::Number { .. }, Input::Text(text)) if !text.trim().is_empty() => {
                Some(self.check_number(text.trim())?)
            }
            (Kind::Bool { .. }, Input::Bool(answer)) => answer.map(Value::Bool),
            (Kind::One { .. }, Input::Picks(picks)) => picks.first().cloned().map(Value::Text),
            (Kind::Many { min, max, .. }, Input::Picks(picks)) if !picks.is_empty() => {
                if min.is_some_and(|min| picks.len() < min) {
                    return Err(format!("Pick at least {}", min.unwrap_or_default()));
                }
                if max.is_some_and(|max| picks.len() > max) {
                    return Err(format!("Pick at most {}", max.unwrap_or_default()));
                }
                Some(Value::Many(picks.clone()))
            }
            _ => None,
        };
        if value.is_none() && self.required {
            return Err("This field is required".into());
        }
        Ok(value)
    }

    fn check_text(&self, text: &str) -> Result<(), String> {
        let Kind::Text {
            min_length,
            max_length,
            pattern,
            format,
            ..
        } = &self.kind
        else {
            return Ok(());
        };
        let length = text.chars().count();
        if let Some(min) = min_length.filter(|min| length < *min) {
            return Err(format!("Write at least {min} characters"));
        }
        if let Some(max) = max_length.filter(|max| length > *max) {
            return Err(format!("Write at most {max} characters"));
        }
        // A pattern that only JavaScript understands is left to the agent.
        if let Some(pattern) = pattern
            && Regex::new(pattern).is_ok_and(|regex| !regex.is_match(text))
        {
            return Err(format!("The text must match {pattern}"));
        }
        let (valid, expected) = match format {
            None => return Ok(()),
            Some(Format::Email) => (
                text.split_once('@')
                    .is_some_and(|(user, host)| !user.is_empty() && !host.is_empty()),
                "an email address",
            ),
            Some(Format::Uri) => (
                text.split_once(':')
                    .is_some_and(|(scheme, rest)| !scheme.is_empty() && !rest.is_empty()),
                "a web address",
            ),
            Some(Format::Date) => (
                NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok(),
                "a date such as 2027-01-31",
            ),
            Some(Format::DateTime) => (
                DateTime::parse_from_rfc3339(text).is_ok(),
                "a time such as 2027-01-31T09:00:00Z",
            ),
        };
        if valid {
            Ok(())
        } else {
            Err(format!("Write {expected}"))
        }
    }

    fn check_number(&self, text: &str) -> Result<Value, String> {
        let Kind::Number {
            min, max, whole, ..
        } = self.kind
        else {
            return Err("This is not a number field".into());
        };
        let (number, value) = if whole {
            let number: i64 = text.parse().map_err(|_| "Write a whole number")?;
            (number as f64, Value::Whole(number))
        } else {
            let number: f64 = text.parse().map_err(|_| "Write a number")?;
            if !number.is_finite() {
                return Err("Write a number".into());
            }
            (number, Value::Number(number))
        };
        if let Some(min) = min.filter(|min| number < *min) {
            return Err(format!("The number must be at least {min}"));
        }
        if let Some(max) = max.filter(|max| number > *max) {
            return Err(format!("The number must be at most {max}"));
        }
        Ok(value)
    }
}

impl Form {
    /// Checks the input of every field, in their order. The errors come with the
    /// keys of their fields.
    pub fn check(
        &self,
        input: impl Fn(&Field) -> Input,
    ) -> Result<Values, BTreeMap<String, String>> {
        let mut values = Values::new();
        let mut errors = BTreeMap::new();
        for field in &self.fields {
            match field.check(&input(field)) {
                Ok(Some(value)) => {
                    values.insert(field.key.clone(), value);
                }
                Ok(None) => {}
                Err(error) => {
                    errors.insert(field.key.clone(), error);
                }
            }
        }
        if errors.is_empty() {
            Ok(values)
        } else {
            Err(errors)
        }
    }

    /// The answered fields with what the user answered, to show afterwards.
    pub fn answers(&self) -> Vec<(&str, String)> {
        let FormAnswer::Sent(values) = &self.answer else {
            return Vec::new();
        };
        let answer = |field: &Field| {
            Some(match values.get(&field.key)? {
                Value::Text(text) => field.choice_title(text).to_owned(),
                Value::Number(number) => number.to_string(),
                Value::Whole(number) => number.to_string(),
                Value::Bool(answer) => if *answer { "Yes" } else { "No" }.to_owned(),
                Value::Many(picks) => picks
                    .iter()
                    .map(|pick| field.choice_title(pick))
                    .collect::<Vec<_>>()
                    .join(", "),
            })
        };
        self.fields
            .iter()
            .filter_map(|field| Some((field.label(), answer(field)?)))
            .collect()
    }
}

impl Field {
    fn choice_title<'a>(&'a self, value: &'a str) -> &'a str {
        let choices = match &self.kind {
            Kind::One { choices, .. } | Kind::Many { choices, .. } => &choices[..],
            _ => &[],
        };
        choices
            .iter()
            .find(|choice| choice.value == value)
            .map_or(value, |choice| &choice.title)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(kind: Kind) -> Field {
        Field {
            key: "k".into(),
            title: None,
            description: None,
            required: false,
            kind,
        }
    }

    fn text_kind() -> Kind {
        Kind::Text {
            default: None,
            min_length: None,
            max_length: None,
            pattern: None,
            format: None,
        }
    }

    fn choices() -> Vec<FormChoice> {
        ["a", "b", "c"]
            .map(|value| FormChoice {
                value: value.into(),
                title: value.to_uppercase(),
                description: None,
            })
            .into()
    }

    fn typed(text: &str) -> Input {
        Input::Text(text.into())
    }

    fn picks(values: &[&str]) -> Input {
        Input::Picks(values.iter().map(|value| (*value).into()).collect())
    }

    #[test]
    fn checks_text() {
        let limited = field(Kind::Text {
            default: Some("ab".into()),
            min_length: Some(2),
            max_length: Some(3),
            pattern: Some("^[a-zñ]+$".into()),
            format: None,
        });
        assert_eq!(limited.initial(), typed("ab"));
        assert_eq!(
            limited.check(&typed("ñañ")),
            Ok(Some(Value::Text("ñañ".into())))
        );
        for wrong in ["a", "abcd", "AB"] {
            assert!(limited.check(&typed(wrong)).is_err(), "{wrong}");
        }
        assert_eq!(limited.check(&typed(" ")), Ok(None));

        for (format, right, wrong) in [
            (Format::Email, "a@b.dev", "a.dev"),
            (Format::Uri, "https://a.dev", "a.dev"),
            (Format::Date, "2027-01-31", "31/01/2027"),
            (Format::DateTime, "2027-01-31T09:00:00Z", "2027-01-31"),
        ] {
            let mut kind = text_kind();
            if let Kind::Text { format: of, .. } = &mut kind {
                *of = Some(format);
            }
            assert!(field(kind.clone()).check(&typed(right)).is_ok(), "{right}");
            assert!(field(kind).check(&typed(wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn checks_numbers() {
        let number = |whole| {
            field(Kind::Number {
                default: Some(2.0),
                min: Some(1.0),
                max: Some(5.0),
                whole,
            })
        };
        assert_eq!(number(true).initial(), typed("2"));
        assert_eq!(number(true).check(&typed("3")), Ok(Some(Value::Whole(3))));
        assert_eq!(
            number(false).check(&typed(" 1.5 ")),
            Ok(Some(Value::Number(1.5)))
        );
        for wrong in ["1.5", "0", "6", "x"] {
            assert!(number(true).check(&typed(wrong)).is_err(), "{wrong}");
        }
        for wrong in ["NaN", "inf", "5.1"] {
            assert!(number(false).check(&typed(wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn checks_choices_and_yes_or_no() {
        let one = field(Kind::One {
            choices: choices(),
            default: Some("b".into()),
        });
        assert_eq!(one.initial(), picks(&["b"]));
        assert_eq!(one.check(&picks(&["a"])), Ok(Some(Value::Text("a".into()))));

        let many = field(Kind::Many {
            choices: choices(),
            default: vec![],
            min: Some(2),
            max: Some(2),
        });
        let two = Value::Many(vec!["a".into(), "c".into()]);
        assert_eq!(many.check(&picks(&["a", "c"])), Ok(Some(two)));
        assert!(many.check(&picks(&["a"])).is_err());
        assert!(many.check(&picks(&["a", "b", "c"])).is_err());
        assert_eq!(many.check(&picks(&[])), Ok(None), "it is optional");

        let yes_no = field(Kind::Bool { default: None });
        assert_eq!(yes_no.check(&yes_no.initial()), Ok(None));
        assert_eq!(
            yes_no.check(&Input::Bool(Some(false))),
            Ok(Some(Value::Bool(false)))
        );
    }

    #[test]
    fn a_form_names_its_wrong_fields_and_shows_its_answers() {
        let with_key = |key: &str, title: Option<&str>, required, kind| Field {
            key: key.into(),
            title: title.map(Into::into),
            required,
            ..field(kind)
        };
        let one = Kind::One {
            choices: choices(),
            default: None,
        };
        let mut form = Form {
            id: "1".into(),
            message: "m".into(),
            fields: vec![
                with_key("pick", Some("Pick"), true, one),
                with_key("note", None, false, text_kind()),
                with_key("odd", None, false, Kind::Unsupported),
            ],
            answer: FormAnswer::Waiting,
        };
        let errors = form.check(Field::initial).unwrap_err();
        assert_eq!(errors.keys().collect::<Vec<_>>(), ["pick"]);

        let values = form
            .check(|field| match &*field.key {
                "pick" => picks(&["b"]),
                _ => typed("hi"),
            })
            .unwrap();
        // An optional field that the app does not know is left out.
        assert_eq!(values.len(), 2);
        form.answer = FormAnswer::Sent(values);
        assert_eq!(
            form.answers(),
            [("Pick", "B".into()), ("note", "hi".into())]
        );

        form.fields[2].required = true;
        let errors = form.check(Field::initial).unwrap_err();
        assert!(errors.contains_key("odd"));
    }
}
