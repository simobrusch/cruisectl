//! The content of a YAML file as a tree. Aliases are kept, never expanded: they
//! could make a small file endless.

use std::collections::HashSet;

use saphyr_parser::{Event, Parser, ScalarStyle, StrInput, Tag};

use super::scalar::{Plain, plain};
use super::{BadWorkflow, MAX_DEPTH};

const MERGE: &str = "<<";

type Entries = Vec<(Node, Node)>;

pub(super) enum Node {
    Null,
    Yes(bool),
    /// A text, or a number in the form in which GitHub writes it.
    Text(String),
    List(Vec<Node>),
    Map(Entries),
    Alias,
    /// A value that GitHub refuses.
    Broken,
}

impl Node {
    /// The text of a single value.
    pub fn text(&self) -> Result<Option<&str>, BadWorkflow> {
        match self {
            Self::Null => Ok(None),
            Self::Yes(yes) => Ok(Some(if *yes { "true" } else { "false" })),
            Self::Text(text) => Ok(Some(text)),
            Self::Alias => Err(BadWorkflow::Alias),
            Self::List(_) | Self::Map(_) | Self::Broken => Err(BadWorkflow::BadInputs),
        }
    }

    /// The entries of a map, or none if nothing was written.
    pub fn entries(&self) -> Result<&[(Node, Node)], BadWorkflow> {
        match self {
            Self::Null => Ok(&[]),
            // It takes over entries from an alias, so some would be missing.
            Self::Map(entries) if get(entries, MERGE).is_some() => Err(BadWorkflow::Alias),
            Self::Map(entries) => unique(entries).map(|()| entries.as_slice()),
            Self::Alias => Err(BadWorkflow::Alias),
            _ => Err(BadWorkflow::BadInputs),
        }
    }
}

/// Like GitHub, takes `a` and `A` for the same name.
fn unique(entries: &Entries) -> Result<(), BadWorkflow> {
    let mut seen = HashSet::new();
    let is_new = entries.iter().map(|(key, _)| {
        let key = key.text()?.unwrap_or_default().to_uppercase();
        Ok(seen.insert(key))
    });
    let is_new: Result<Vec<bool>, BadWorkflow> = is_new.collect();
    let are_unique = is_new?.into_iter().all(|is_new| is_new);
    are_unique.then_some(()).ok_or(BadWorkflow::BadInputs)
}

pub(super) fn get<'a>(entries: &'a [(Node, Node)], name: &str) -> Option<&'a Node> {
    let is_wanted = |(key, _): &&(Node, Node)| matches!(key.text(), Ok(Some(key)) if key == name);
    entries.iter().find(is_wanted).map(|(_, value)| value)
}

pub(super) struct Reader<'a> {
    parser: Parser<'a, StrInput<'a>>,
    last_line: usize,
}

impl<'a> Reader<'a> {
    pub fn new(yaml: &'a str) -> Self {
        Self {
            parser: Parser::new_from_str(yaml),
            // The end of the file counts as a line of its own.
            last_line: yaml.lines().count(),
        }
    }

    /// The only document of the file. GitHub refuses a second one.
    pub fn document(&mut self) -> Result<Node, BadWorkflow> {
        let mut found = None;
        loop {
            match self.next()? {
                Event::DocumentStart(_) if found.is_some() => {
                    return Err(BadWorkflow::ManyDocuments);
                }
                Event::StreamStart | Event::DocumentStart(_) | Event::DocumentEnd => {}
                Event::StreamEnd => return found.ok_or(BadWorkflow::NoWorkflow),
                event => found = Some(self.node(event, 1)?),
            }
        }
    }

    fn next(&mut self) -> Result<Event<'a>, BadWorkflow> {
        match self.parser.next_event() {
            Some(Ok((event, _))) => Ok(event),
            Some(Err(error)) => {
                let line = error.marker().line().min(self.last_line);
                Err(BadWorkflow::Broken(line))
            }
            None => Err(BadWorkflow::NoWorkflow),
        }
    }

    fn node(&mut self, event: Event, depth: usize) -> Result<Node, BadWorkflow> {
        match event {
            Event::Scalar(text, style, _, tag) => {
                Ok(value(text.into_owned(), style, tag.as_deref()))
            }
            Event::Alias(_) => Ok(Node::Alias),
            _ if depth > MAX_DEPTH => Err(BadWorkflow::TooDeep),
            Event::SequenceStart(..) => self.list(depth),
            Event::MappingStart(..) => self.map(depth),
            _ => Err(BadWorkflow::NoWorkflow),
        }
    }

    fn list(&mut self, depth: usize) -> Result<Node, BadWorkflow> {
        let mut list = Vec::new();
        loop {
            match self.next()? {
                Event::SequenceEnd => return Ok(Node::List(list)),
                event => list.push(self.node(event, depth + 1)?),
            }
        }
    }

    fn map(&mut self, depth: usize) -> Result<Node, BadWorkflow> {
        let mut entries = Vec::new();
        loop {
            let key = match self.next()? {
                Event::MappingEnd => return Ok(Node::Map(entries)),
                event => self.node(event, depth + 1)?,
            };
            let event = self.next()?;
            entries.push((key, self.node(event, depth + 1)?));
        }
    }
}

/// A tag such as `!!int` says what the value must be.
fn value(text: String, style: ScalarStyle, tag: Option<&Tag>) -> Node {
    let is_plain = style == ScalarStyle::Plain;
    let kind = tag.map(|tag| (tag.is_yaml_core_schema(), tag.suffix.as_str()));
    let found = match kind {
        Some((true, "str")) => return Node::Text(text),
        Some(_) if !is_plain => return Node::Broken,
        None if !is_plain => return Node::Text(text),
        _ => plain(&text),
    };
    let wanted = match found {
        Plain::Null => "null",
        Plain::Yes(_) => "bool",
        Plain::Number(_) => "int float",
        Plain::Text | Plain::TooLarge => "",
    };
    if kind.is_some_and(|(is_core, name)| !is_core || !wanted.split(' ').any(|w| w == name)) {
        return Node::Broken;
    }
    match found {
        Plain::Null => Node::Null,
        Plain::Yes(yes) => Node::Yes(yes),
        Plain::Number(number) => Node::Text(number),
        Plain::Text => Node::Text(text),
        Plain::TooLarge => Node::Broken,
    }
}
