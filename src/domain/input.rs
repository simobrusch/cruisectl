//! What a workflow asks for when it is started by hand.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Input {
    pub name: String,
    pub about: String,
    pub kind: InputKind,
    pub required: bool,
    /// Can have several lines.
    pub default: Option<Given>,
}

/// A value from the workflow file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Given {
    /// What GitHub must get. It can hold anything, so never show it.
    pub raw: String,
    /// Safe to show, but perhaps changed or cut.
    pub shown: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputKind {
    Text,
    /// Yes or no.
    Yes,
    Number,
    Choice(Vec<Given>),
    /// The name of a deployment environment.
    Environment,
}
