//! Builds single nodes of a document.

use serde_json::{Map, Value, json};

use super::node::{children, kind};
use super::tree::Style;

/// A node, without a content that would be empty.
pub(super) fn node(kind: &str, content: Vec<Value>) -> Value {
    let mut fields = Map::new();
    fields.insert("type".into(), kind.into());
    if !content.is_empty() {
        fields.insert("content".into(), Value::Array(content));
    }
    Value::Object(fields)
}

pub(super) fn with_attrs(kind: &str, attrs: Value, content: Vec<Value>) -> Value {
    with(node(kind, content), "attrs", attrs)
}

/// The node with one field set.
pub(super) fn with(node: Value, name: &str, value: Value) -> Value {
    match node {
        Value::Object(mut fields) => {
            fields.insert(name.into(), value);
            Value::Object(fields)
        }
        other => other,
    }
}

pub(super) fn renamed(node: Value, from: &str, to: &str) -> Value {
    if kind(&node) == from {
        with(node, "type", to.into())
    } else {
        node
    }
}

pub(super) fn paragraph(content: Vec<Value>) -> Value {
    node("paragraph", content)
}

pub(super) fn code(language: &str, text: &str) -> Value {
    let content = (!text.is_empty()).then(|| text_node(text, &Style::default()));
    let block = node("codeBlock", content.into_iter().collect());
    if language.is_empty() {
        block
    } else {
        with(block, "attrs", json!({ "language": language }))
    }
}

pub(super) fn text_node(text: &str, style: &Style) -> Value {
    let mark = |set: bool, kind: &str| set.then(|| json!({ "type": kind }));
    let link = style.link.as_ref().map(|link| {
        let attrs = json!({"href": link.href});
        let title = (!link.title.is_empty()).then(|| json!(link.title));
        let attrs = match title {
            Some(title) => with(attrs, "title", title),
            None => attrs,
        };
        json!({"type": "link", "attrs": attrs})
    });
    let marks = [
        mark(style.strong, "strong"),
        mark(style.em, "em"),
        mark(style.strike, "strike"),
        mark(style.code, "code"),
        link,
    ];
    let marks: Vec<Value> = marks.into_iter().flatten().collect();
    let node = json!({"type": "text", "text": text});
    if marks.is_empty() {
        node
    } else {
        with(node, "marks", Value::Array(marks))
    }
}

/// The content of several paragraphs, with breaks between them.
pub(super) fn one_line(paragraphs: &[Value]) -> Vec<Value> {
    let mut content = Vec::new();
    for paragraph in paragraphs {
        if !content.is_empty() {
            content.push(json!({"type": "hardBreak"}));
        }
        content.extend(children(paragraph).iter().cloned());
    }
    content
}
