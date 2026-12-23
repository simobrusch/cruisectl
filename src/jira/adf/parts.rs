//! Cuts lists and quotes where something is lifted out of them.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::build::{node, with_attrs};

/// A list or quote that is cut in two wherever something is lifted out.
pub(super) struct Parts {
    kind: &'static str,
    /// The number of the next entry.
    number: Option<u64>,
    done: Vec<Part>,
    open: Vec<Value>,
    /// The old lists of the tasks in `open`.
    list_ids: Vec<String>,
}

enum Part {
    Holder { attrs: Value, content: Vec<Value> },
    Lifted(Value),
}

impl Parts {
    pub fn new(kind: &'static str) -> Self {
        Self {
            kind,
            number: None,
            done: Vec::new(),
            open: Vec::new(),
            list_ids: Vec::new(),
        }
    }

    pub fn numbered(number: u64) -> Self {
        Self {
            number: Some(number),
            ..Self::new("orderedList")
        }
    }

    pub fn is_empty(&self) -> bool {
        self.done.is_empty() && self.open.is_empty()
    }

    pub fn add(&mut self, node: Value) {
        self.open.push(node);
    }

    pub fn add_task(&mut self, node: Value, list_id: String) {
        self.list_ids.push(list_id);
        self.add(node);
    }

    pub fn lift(&mut self, node: Value) {
        self.close();
        self.done.push(Part::Lifted(node));
    }

    fn close(&mut self) {
        if self.open.is_empty() {
            return;
        }
        let content = std::mem::take(&mut self.open);
        let attrs = match self.number {
            Some(number) => {
                self.number = Some(number.saturating_add(content.len() as u64));
                json!({ "order": number })
            }
            None => json!(most_frequent(&std::mem::take(&mut self.list_ids))),
        };
        self.done.push(Part::Holder { attrs, content });
    }

    pub fn finish(self) -> Vec<Value> {
        self.finish_with(|_| None)
    }

    /// `attrs` gives those of a list of tasks by its old id.
    pub fn finish_with(mut self, mut attrs: impl FnMut(String) -> Option<Value>) -> Vec<Value> {
        self.close();
        let kind = self.kind;
        let write = |part| match part {
            Part::Lifted(node) => node,
            Part::Holder {
                attrs: Value::String(id),
                content,
            } => match attrs(id) {
                Some(attrs) => with_attrs(kind, attrs, content),
                None => node(kind, content),
            },
            Part::Holder { attrs, content } => with_attrs(kind, attrs, content),
        };
        self.done.into_iter().map(write).collect()
    }
}

/// The list that most of the tasks come from. A new task comes from none.
fn most_frequent(ids: &[String]) -> &str {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for id in ids.iter().filter(|id| !id.is_empty()) {
        *counts.entry(id).or_default() += 1;
    }
    let most = counts.values().max();
    let first = ids.iter().find(|id| counts.get(id.as_str()) == most);
    first.filter(|_| most.is_some()).map_or("", String::as_str)
}
