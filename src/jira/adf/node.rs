//! Looking into a node without trusting its shape.

use serde_json::Value;

use crate::domain::Missing;

/// The type of the node, or nothing.
pub(super) fn kind(node: &Value) -> &str {
    node.get("type").and_then(Value::as_str).unwrap_or("")
}

/// The content of the node. A string where the list should be counts as one
/// piece of text.
pub(super) fn children(node: &Value) -> &[Value] {
    match node.get("content") {
        Some(Value::Array(nodes)) => nodes,
        Some(text @ Value::String(_)) => std::slice::from_ref(text),
        _ => &[],
    }
}

pub(super) fn attr<'a>(node: &'a Value, name: &str) -> Option<&'a Value> {
    node.get("attrs")?.get(name)
}

/// An attribute with text in it. An empty one counts as missing.
pub(super) fn attr_text<'a>(node: &'a Value, name: &str) -> Option<&'a str> {
    attr(node, name)?.as_str().filter(|text| !text.is_empty())
}

pub(super) fn is_list(kind: &str) -> bool {
    matches!(
        kind,
        "bulletList" | "orderedList" | "taskList" | "decisionList"
    )
}

/// Whether we know what a node of this kind is. One without a kind is no part of
/// a document, so nothing is missing there.
fn is_known(node: &Value) -> bool {
    let kind = kind(node);
    let others = [
        "",
        "doc",
        "paragraph",
        "heading",
        "codeBlock",
        "rule",
        "blockquote",
        "panel",
        "table",
        "tableRow",
        "tableCell",
        "tableHeader",
        "listItem",
        "taskItem",
        "blockTaskItem",
        "decisionItem",
        "expand",
        "nestedExpand",
        "caption",
        "layoutSection",
        "layoutColumn",
        "media",
        "mediaSingle",
        "mediaGroup",
        "blockCard",
        "embedCard",
    ];
    is_inline(node) || is_list(kind) || others.contains(&kind)
}

/// What can't be read of this node itself.
pub(super) fn missing(node: &Value) -> Option<Missing> {
    match kind(node) {
        "syncBlock" | "bodiedSyncBlock" => Some(Missing::SyncedBlock),
        "extension" | "bodiedExtension" | "inlineExtension" => Some(Missing::Extension),
        _ => (!is_known(node)).then_some(Missing::Unknown),
    }
}

/// Whether anything in the node or below it can't be read. It doesn't recurse,
/// so any depth is fine.
pub(super) fn holds_missing(node: &Value) -> bool {
    let mut waiting = vec![node];
    while let Some(node) = waiting.pop() {
        if missing(node).is_some() {
            return true;
        }
        waiting.extend(children(node));
    }
    false
}

/// Whether the node stands inside a line. A bare string or a node with text and
/// no type counts too.
pub(super) fn is_inline(node: &Value) -> bool {
    match kind(node) {
        "" => node.is_string() || node.get("text").is_some(),
        kind => matches!(
            kind,
            "text"
                | "hardBreak"
                | "mention"
                | "emoji"
                | "date"
                | "status"
                | "inlineCard"
                | "placeholder"
                | "inlineExtension"
                | "mediaInline"
        ),
    }
}
