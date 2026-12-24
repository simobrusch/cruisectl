//! TOML, YAML, JSON and INI as one kind of tree. Its depth is limited, so a
//! recursion can walk through it.

use std::collections::HashSet;

use saphyr_parser::{Event, Parser, ScalarStyle, StrInput};
use toml::de::{DeTable, DeValue};

/// People hardly go beyond ten.
const MAX_DEPTH: usize = 64;

#[derive(Clone, Copy)]
pub(super) enum Format {
    Toml,
    Yaml,
    Json,
    Ini,
}

#[derive(PartialEq)]
pub(super) enum Node {
    /// Surely a text, however it is written.
    Text(String),
    /// A number, a switch or anything else that quotes would change, as written.
    Plain(String),
    List(Vec<Self>),
    Map(Vec<(String, Self)>),
}

impl Node {
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) | Self::Plain(text) => Some(text),
            Self::List(_) | Self::Map(_) => None,
        }
    }

    /// `None` if a key is there twice, as tools don't agree on what that means.
    fn map(entries: Vec<(String, Self)>) -> Option<Self> {
        let mut seen = HashSet::new();
        let is_clear = entries.iter().all(|(key, _)| seen.insert(key.as_str()));
        is_clear.then_some(Self::Map(entries))
    }
}

/// Whether a list of words, with spaces between them, has this one.
pub(super) fn has(words: &str, word: &str) -> bool {
    words.split_whitespace().any(|known| known == word)
}

/// `None` if nobody can say for sure what the file means.
pub(super) fn read(source: &str, format: Format) -> Option<Node> {
    let source = source.trim_start_matches('\u{feff}');
    match format {
        Format::Toml => Some(toml_table(DeTable::parse(source).ok()?.get_ref())),
        Format::Yaml => Yaml(Parser::new_from_str(source)).document(),
        // YAML knows everything that JSON has.
        Format::Json => Yaml(Parser::new_from_str(&without_comments(source)?)).document(),
        Format::Ini => ini(source),
    }
}

/// The parser refuses a file that is nested too deeply for a recursion.
fn toml_table(table: &DeTable) -> Node {
    let entries = table.iter();
    let entries = entries.map(|(key, value)| (key.get_ref().to_string(), toml(value.get_ref())));
    Node::Map(entries.collect())
}

fn toml(value: &DeValue) -> Node {
    match value {
        DeValue::Table(table) => toml_table(table),
        DeValue::Array(array) => {
            Node::List(array.iter().map(|value| toml(value.get_ref())).collect())
        }
        DeValue::String(text) => Node::Text(text.to_string()),
        // `0b11` is another number than `11`.
        DeValue::Integer(number) => {
            Node::Plain(format!("{}{}", base(number.radix()), number.as_str()))
        }
        DeValue::Float(number) => Node::Plain(number.as_str().into()),
        DeValue::Boolean(yes) => Node::Plain(yes.to_string()),
        DeValue::Datetime(time) => Node::Plain(time.to_string()),
    }
}

fn base(radix: u32) -> &'static str {
    match radix {
        2 => "0b",
        8 => "0o",
        16 => "0x",
        _ => "",
    }
}

/// Aliases are refused: they could make a small file endless. So are types, and
/// more than one document.
struct Yaml<'a>(Parser<'a, StrInput<'a>>);

impl<'a> Yaml<'a> {
    fn document(&mut self) -> Option<Node> {
        let mut found = None;
        loop {
            match self.next()? {
                Event::StreamStart | Event::DocumentStart(_) | Event::DocumentEnd => {}
                Event::StreamEnd => return Some(found.unwrap_or(Node::Map(Vec::new()))),
                _ if found.is_some() => return None,
                event => found = Some(self.node(event, 0)?),
            }
        }
    }

    fn next(&mut self) -> Option<Event<'a>> {
        Some(self.0.next_event()?.ok()?.0)
    }

    fn node(&mut self, event: Event<'a>, depth: usize) -> Option<Node> {
        match event {
            _ if depth > MAX_DEPTH => None,
            Event::Scalar(text, style, _, None) => Some(scalar(text.into_owned(), style)),
            Event::SequenceStart(_, None) => {
                let mut nodes = Vec::new();
                loop {
                    match self.next()? {
                        Event::SequenceEnd => return Some(Node::List(nodes)),
                        event => nodes.push(self.node(event, depth + 1)?),
                    }
                }
            }
            Event::MappingStart(_, None) => {
                let mut entries = Vec::new();
                loop {
                    let key = match self.next()? {
                        Event::MappingEnd => return Node::map(entries),
                        Event::Scalar(key, _, _, None) => key.into_owned(),
                        _ => return None,
                    };
                    let event = self.next()?;
                    entries.push((key, self.node(event, depth + 1)?));
                }
            }
            _ => None,
        }
    }
}

fn scalar(text: String, style: ScalarStyle) -> Node {
    const WORDS: &str = "false n no null off on true y yes ~";
    let is_plain = style == ScalarStyle::Plain;
    let is_word = text.is_empty() || has(WORDS, &text.to_ascii_lowercase());
    let is_number = text.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c));
    if is_plain && (is_word || is_number) {
        Node::Plain(text)
    } else {
        Node::Text(text)
    }
}

/// People write comments into JSON, and tabs, which YAML doesn't like. `None` if
/// it has a `#`, which only YAML takes for a comment.
fn without_comments(json: &str) -> Option<String> {
    let mut code = String::with_capacity(json.len());
    let mut rest = json;
    while let Some(at) = rest.find(['"', '/', '\t', '#']) {
        code += &rest[..at];
        rest = &rest[at..];
        let end = if rest.starts_with('"') {
            let end = end_of_text(rest);
            code += &rest[..end];
            end
        } else if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            code.push(' ');
            rest.find("*/")? + 2
        } else if rest.starts_with('\t') {
            code.push(' ');
            1
        } else {
            return None;
        };
        rest = &rest[end..];
    }
    Some(code + rest)
}

/// Where a text in quotes ends.
fn end_of_text(json: &str) -> usize {
    let mut is_escaped = false;
    let end = json.bytes().skip(1).position(|byte| {
        let is_end = byte == b'"' && !is_escaped;
        is_escaped = byte == b'\\' && !is_escaped;
        is_end
    });
    end.map_or(json.len(), |end| end + 2)
}

/// The settings of Python tools. A line that starts with a space belongs to the
/// key before.
fn ini(source: &str) -> Option<Node> {
    let mut sections: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for line in source.lines() {
        let content = line.trim();
        if content.is_empty() || content.starts_with(['#', ';']) {
            continue;
        }
        if let Some(section) = line.strip_prefix('[') {
            sections.push((section.strip_suffix(']')?.into(), Vec::new()));
            continue;
        }
        let (_, entries) = sections.last_mut()?;
        match entries.last_mut() {
            Some((_, value)) if line.starts_with([' ', '\t']) => {
                value.extend(["\n", content]);
            }
            _ => {
                let (key, value) = content.split_once(['=', ':'])?;
                entries.push((key.trim().into(), value.trim().into()));
            }
        }
    }
    let section = |(name, entries): (String, Vec<(String, String)>)| {
        let entries = entries
            .into_iter()
            .map(|(key, value)| (key, Node::Plain(value)));
        Some((name, Node::map(entries.collect())?))
    };
    Node::map(sections.into_iter().map(section).collect::<Option<_>>()?)
}
