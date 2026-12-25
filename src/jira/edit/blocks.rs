//! Merges two versions of a description by its blocks at the top.

use serde_json::{Map, Value, json};

use super::super::adf;

/// What stands instead of blocks that can't be shown as Markdown.
pub(super) const NOT_SHOWN: &str = "(This can only be shown in the browser.)";

pub(super) struct Merged {
    pub document: Value,
    /// Whether it has something that only the others changed.
    pub has_theirs: bool,
    /// The places that both changed. The document has the version of the user.
    pub conflicts: Vec<Place>,
}

/// The versions of one place: when the user began, of the others, of the user.
pub(super) struct Place {
    pub old: Vec<Value>,
    pub theirs: Vec<Value>,
    pub mine: Vec<Value>,
}

/// Blocks with what they are compared by.
struct Version<'a> {
    blocks: &'a [Value],
    keys: Vec<String>,
}

impl<'a> Version<'a> {
    fn new(document: &'a Value) -> Self {
        let blocks = document["content"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        let keys = blocks.iter().map(|block| bare(block).to_string());
        Self {
            blocks,
            keys: keys.collect(),
        }
    }

    fn keys(&self) -> Vec<&str> {
        self.keys.iter().map(String::as_str).collect()
    }

    /// Where each of these blocks is in the other version.
    fn places_in(&self, other: &Self) -> Vec<Option<usize>> {
        let mut places = vec![None; self.keys.len()];
        for (at, old) in adf::align(&self.keys(), &other.keys())
            .into_iter()
            .enumerate()
        {
            if let Some(old) = old {
                places[old] = Some(at);
            }
        }
        places
    }
}

/// Whether two documents say the same. Jira gives new IDs when it saves.
pub(super) fn is_same(one: &Value, other: &Value) -> bool {
    let (one, other) = (bare(one), bare(other));
    // An empty document is no description.
    let is_empty = |document: &Value| {
        let content = document["content"].as_array();
        document.is_null() || content.is_some_and(Vec::is_empty)
    };
    one == other || is_empty(&one) && is_empty(&other)
}

/// Keeps all that only one side changed. `null` is a document without blocks.
pub(super) fn merge(old: &Value, theirs: &Value, mine: &Value) -> Merged {
    let [old_blocks, their_blocks, my_blocks] = [old, theirs, mine].map(Version::new);
    let (in_theirs, in_mine) = (
        old_blocks.places_in(&their_blocks),
        old_blocks.places_in(&my_blocks),
    );
    let mut merging = Merging {
        versions: [&old_blocks, &their_blocks, &my_blocks],
        content: Vec::new(),
        has_theirs: false,
        conflicts: Vec::new(),
    };
    let mut start = [0; 3];
    for at in 0..old_blocks.blocks.len() {
        if let (Some(their), Some(my)) = (in_theirs[at], in_mine[at]) {
            merging.between(start, [at, their, my]);
            merging.content.push(their_blocks.blocks[their].clone());
            start = [at + 1, their + 1, my + 1];
        }
    }
    let end = [&old_blocks, &their_blocks, &my_blocks].map(|version| version.blocks.len());
    merging.between(start, end);
    let Merging {
        content,
        has_theirs,
        conflicts,
        ..
    } = merging;
    Merged {
        document: with_content(theirs, mine, content),
        has_theirs,
        conflicts,
    }
}

fn with_content(theirs: &Value, mine: &Value, content: Vec<Value>) -> Value {
    if content.is_empty() {
        return Value::Null;
    }
    let frame = [theirs, mine].into_iter().find_map(Value::as_object);
    let frame = frame.cloned().unwrap_or_default();
    let content = [("content".to_string(), Value::Array(content))];
    Value::Object(frame.into_iter().chain(content).collect())
}

struct Merging<'a> {
    /// The old one, theirs and mine.
    versions: [&'a Version<'a>; 3],
    content: Vec<Value>,
    has_theirs: bool,
    conflicts: Vec<Place>,
}

impl Merging<'_> {
    /// The blocks between two that all versions have.
    fn between(&mut self, start: [usize; 3], end: [usize; 3]) {
        let length = |at: usize| end[at] - start[at];
        // Blocks beside each other, each changed by at most one side.
        if length(0) == length(1) && length(0) == length(2) {
            for step in 0..length(0) {
                let one = start.map(|at| at + step);
                self.place(one, one.map(|at| at + 1));
            }
        } else {
            self.place(start, end);
        }
    }

    fn place(&mut self, start: [usize; 3], end: [usize; 3]) {
        let keys = |at: usize| &self.versions[at].keys[start[at]..end[at]];
        let blocks = |at: usize| self.versions[at].blocks[start[at]..end[at]].to_vec();
        let (old, theirs, mine) = (keys(0), keys(1), keys(2));
        if theirs == old {
            self.content.extend(blocks(2));
        } else if mine == old || mine == theirs {
            self.has_theirs |= mine != theirs;
            self.content.extend(blocks(1));
        } else {
            let place = Place {
                old: blocks(0),
                theirs: blocks(1),
                mine: blocks(2),
            };
            self.content.extend(place.mine.clone());
            self.conflicts.push(place);
        }
    }
}

/// The blocks as Markdown.
pub(super) fn text(blocks: &[Value]) -> String {
    if blocks.is_empty() {
        return String::new();
    }
    let document = json!({"type": "doc", "version": 1, "content": blocks});
    let open = adf::open(&document);
    open.map_or_else(
        |_| NOT_SHOWN.into(),
        |open| open.text().trim_end().to_string(),
    )
}

/// The node without what Jira changes on its own when it saves.
fn bare(node: &Value) -> Value {
    match node {
        Value::Object(parts) => {
            let parts = parts.iter().filter(|(name, _)| *name != "localId");
            let parts = parts.map(|(name, value)| (name.clone(), bare(value)));
            let is_filled = |(name, value): &(String, Value)| {
                let is_empty = match value {
                    Value::Object(parts) => parts.is_empty(),
                    Value::Array(list) => list.is_empty(),
                    Value::Null => true,
                    _ => false,
                };
                !(is_empty && matches!(name.as_str(), "attrs" | "marks" | "content"))
            };
            Value::Object(parts.filter(is_filled).collect::<Map<_, _>>())
        }
        Value::Array(list) => Value::Array(list.iter().map(bare).collect()),
        other => other.clone(),
    }
}
