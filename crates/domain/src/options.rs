//! Choices that a session offers, such as its model.

#[derive(Clone, Debug, PartialEq)]
pub struct SessionOption {
    pub id: String,
    pub name: String,
    pub kind: OptionKind,
    /// The id of the active choice.
    pub current: String,
    pub choices: Vec<Choice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionKind {
    Model,
    /// How the agent asks for permissions.
    Mode,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

impl SessionOption {
    /// The name of the active choice, or its id when it is not one of the choices.
    pub fn current_name(&self) -> &str {
        let choice = self.choices.iter().find(|choice| choice.id == self.current);
        choice.map_or(&self.current, |choice| &choice.name)
    }
}
