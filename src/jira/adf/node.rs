//! Looking into a node without trusting its shape.

use serde_json::Value;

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
