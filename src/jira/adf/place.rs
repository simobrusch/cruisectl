//! Which block Jira allows in which other, by its published schema.

use serde_json::Value;

use super::node::kind;

const IN_ITEM: [&str; 7] = [
    "paragraph",
    "bulletList",
    "orderedList",
    "taskList",
    "mediaSingle",
    "codeBlock",
    "extension",
];
const IN_QUOTE: [&str; 7] = [
    "paragraph",
    "bulletList",
    "orderedList",
    "codeBlock",
    "mediaSingle",
    "mediaGroup",
    "extension",
];
const IN_CELL: [&str; 16] = [
    "paragraph",
    "panel",
    "blockquote",
    "orderedList",
    "bulletList",
    "rule",
    "heading",
    "codeBlock",
    "mediaSingle",
    "mediaGroup",
    "decisionList",
    "taskList",
    "blockCard",
    "embedCard",
    "extension",
    "nestedExpand",
];

const IN_EXPAND: [&str; 13] = [
    "paragraph",
    "heading",
    "mediaSingle",
    "mediaGroup",
    "codeBlock",
    "bulletList",
    "orderedList",
    "taskList",
    "decisionList",
    "rule",
    "panel",
    "blockquote",
    "extension",
];

/// Where a block stands, apart from the top of the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Item,
    Quote,
    Cell,
    /// An expand in a cell.
    Expand,
}

pub(super) fn fits(place: Place, node: &Value) -> bool {
    let kinds = match place {
        Place::Item => IN_ITEM.as_slice(),
        Place::Quote => &IN_QUOTE,
        Place::Cell => &IN_CELL,
        Place::Expand => &IN_EXPAND,
    };
    kinds.contains(&kind(node)) && marks_fit(place, node)
}

pub(super) fn has_no_marks(node: &Value) -> bool {
    let marks = node.get("marks").and_then(Value::as_array);
    marks.is_none_or(Vec::is_empty)
}

/// Alignment and the like is not allowed everywhere. Pictures and macros may
/// have their marks in any place.
fn marks_fit(place: Place, node: &Value) -> bool {
    if matches!(kind(node), "mediaSingle" | "extension") {
        return true;
    }
    let marks = node.get("marks").and_then(Value::as_array);
    let in_quote = place == Place::Quote;
    marks.into_iter().flatten().all(|mark| {
        !in_quote
            && matches!(
                (place, kind(node), kind(mark)),
                (_, "paragraph", "fontSize")
                    | (Place::Cell, "paragraph" | "heading", "alignment")
                    | (Place::Cell, "heading", "indentation")
            )
    })
}
