//! What a pull request of an agent has to know about its repository.

use crate::domain::Person;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AboutRepo {
    /// Whose login has read this.
    pub me: Person,
    /// `None` if GitHub doesn't say. Treat it as public then.
    pub is_public: Option<bool>,
    /// The default branch.
    pub base: String,
    /// Of the pull requests that were merged last, the newest first.
    pub titles: Vec<String>,
    /// Those that GitHub offers for a new pull request, also from another repository of the
    /// same owner.
    pub templates: Vec<NamedTemplate>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedTemplate {
    pub name: String,
    /// `None` if GitHub doesn't show it.
    pub text: Option<String>,
}
