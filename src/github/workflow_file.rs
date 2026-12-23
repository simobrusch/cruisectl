//! Reads from a workflow file what it asks for when it is started by hand.

use thiserror::Error;

use super::log_text::{tidy, tidy_lines};
use crate::domain::{Given, Input, InputKind};

mod scalar;
mod tree;

#[cfg(test)]
mod scalar_tests;
#[cfg(test)]
mod tests;

use tree::{Node, Reader, get};

const MAX_BYTES: usize = 256 * 1024;
const MAX_DEPTH: usize = 20;
const START: &str = "workflow_dispatch";

/// Why a workflow file can't be read.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum BadWorkflow {
    #[error("the workflow file is larger than 256 kB")]
    TooLarge,
    #[error("the workflow file is nested too deeply")]
    TooDeep,
    #[error("the inputs of the workflow use YAML aliases (`*name`), which cruisectl doesn't read")]
    Alias,
    #[error("the workflow file is broken at line {0}")]
    Broken(usize),
    #[error("the workflow file holds more than one YAML document")]
    ManyDocuments,
    #[error("the file isn't a workflow")]
    NoWorkflow,
    #[error("the inputs of the workflow can't be read")]
    BadInputs,
}

/// `None` if the workflow can't be started by hand.
///
/// Aliases may stand anywhere except on the way to the inputs.
pub fn inputs(yaml: &str) -> Result<Option<Vec<Input>>, BadWorkflow> {
    if yaml.len() > MAX_BYTES {
        return Err(BadWorkflow::TooLarge);
    }
    let file = Reader::new(yaml).document()?;
    if !matches!(file, Node::Map(_)) {
        return Err(BadWorkflow::NoWorkflow);
    }
    let file = file.entries()?;
    // YAML 1.1 reads `on` as a boolean, and its tools write it back as `true`.
    match get(file, "on").or_else(|| get(file, "true")) {
        Some(Node::List(events)) => is_in(events).map(|is_in| is_in.then(Vec::new)),
        Some(on @ Node::Map(_)) => {
            let start = get(on.entries()?, START);
            start.map(all_inputs).transpose()
        }
        Some(on) => Ok((on.text()? == Some(START)).then(Vec::new)),
        None => Ok(None),
    }
}

/// Whether the events include the start by hand.
fn is_in(events: &[Node]) -> Result<bool, BadWorkflow> {
    let is_start = |event: &Node| matches!(event.text(), Ok(Some(START)));
    let has_alias = events.iter().any(|event| matches!(event, Node::Alias));
    match events.iter().any(is_start) {
        false if has_alias => Err(BadWorkflow::Alias),
        is_in => Ok(is_in),
    }
}

fn all_inputs(start: &Node) -> Result<Vec<Input>, BadWorkflow> {
    match get(start.entries()?, "inputs") {
        Some(inputs) => inputs.entries()?.iter().map(input).collect(),
        None => Ok(Vec::new()),
    }
}

fn input((name, about): &(Node, Node)) -> Result<Input, BadWorkflow> {
    // GitHub gets the name back, so it must not be changed by cleaning it.
    let name = name
        .text()?
        .filter(|name| !name.is_empty() && tidy(name) == **name);
    let entries = about.entries()?;
    let text = |key| get(entries, key).map_or(Ok(None), Node::text);
    let required = match get(entries, "required") {
        None | Some(Node::Null) => false,
        Some(Node::Yes(yes)) => *yes,
        Some(Node::Alias) => return Err(BadWorkflow::Alias),
        Some(_) => return Err(BadWorkflow::BadInputs),
    };
    Ok(Input {
        name: name.ok_or(BadWorkflow::BadInputs)?.into(),
        about: tidy(text("description")?.unwrap_or_default().trim()),
        kind: kind(text("type")?, options(get(entries, "options"))?)?,
        required,
        default: text("default")?.map(|value| Given {
            raw: value.into(),
            shown: tidy_lines(value),
        }),
    })
}

fn kind(name: Option<&str>, options: Vec<Given>) -> Result<InputKind, BadWorkflow> {
    match name {
        None | Some("string") => Ok(InputKind::Text),
        Some("boolean") => Ok(InputKind::Yes),
        Some("number") => Ok(InputKind::Number),
        Some("environment") => Ok(InputKind::Environment),
        // Nothing could be chosen without options.
        Some("choice") if !options.is_empty() => Ok(InputKind::Choice(options)),
        Some(_) => Err(BadWorkflow::BadInputs),
    }
}

fn options(options: Option<&Node>) -> Result<Vec<Given>, BadWorkflow> {
    match options {
        None | Some(Node::Null) => Ok(Vec::new()),
        Some(Node::List(options)) => options.iter().map(option).collect(),
        Some(Node::Alias) => Err(BadWorkflow::Alias),
        Some(_) => Err(BadWorkflow::BadInputs),
    }
}

fn option(option: &Node) -> Result<Given, BadWorkflow> {
    let raw = option.text()?.ok_or(BadWorkflow::BadInputs)?;
    Ok(Given {
        raw: raw.into(),
        shown: tidy(raw),
    })
}
