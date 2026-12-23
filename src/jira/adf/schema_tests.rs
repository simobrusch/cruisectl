//! Checks a document against the rules of the published ADF schema, as far as
//! they matter for what we write: which node may stand where, what it needs,
//! and which marks go together.

use serde_json::{Value, json};

use crate::jira::adf::node::{attr, kind};

const INLINE: &str = "text hardBreak mention emoji date status inlineCard placeholder \
    inlineExtension mediaInline";
const IN_DOC: &str = "paragraph heading codeBlock rule blockquote panel table bulletList \
    orderedList taskList decisionList expand mediaSingle mediaGroup blockCard embedCard \
    extension bodiedExtension layoutSection syncBlock bodiedSyncBlock";
const IN_CELL: &str = "paragraph panel blockquote orderedList bulletList rule heading codeBlock \
    mediaSingle mediaGroup decisionList taskList blockCard embedCard extension nestedExpand";
const IN_PANEL: &str = "paragraph heading bulletList orderedList blockCard mediaGroup \
    mediaSingle codeBlock taskList rule decisionList extension";

/// What may stand in a node, how many of it are needed, and which attributes
/// it can't be without. `None` for a node whose inside isn't checked here.
fn rule(kind: &str) -> Option<(&'static str, usize, &'static [&'static str])> {
    Some(match kind {
        "doc" => (IN_DOC, 0, &[]),
        "paragraph" => (INLINE, 0, &[]),
        "heading" => (INLINE, 0, &["level"]),
        "codeBlock" => ("text", 0, &[]),
        "rule" | "hardBreak" | "text" => ("", 0, &[]),
        "blockquote" => (
            "paragraph orderedList bulletList codeBlock mediaSingle mediaGroup extension",
            1,
            &[],
        ),
        "bulletList" | "orderedList" => ("listItem", 1, &[]),
        "listItem" => (
            "paragraph bulletList orderedList taskList mediaSingle codeBlock extension",
            1,
            &[],
        ),
        "taskList" => ("taskItem taskList blockTaskItem", 1, &["localId"]),
        "taskItem" => (INLINE, 0, &["localId", "state"]),
        "table" => ("tableRow", 1, &[]),
        "tableRow" => ("tableCell tableHeader", 0, &[]),
        "tableCell" | "tableHeader" => (IN_CELL, 1, &[]),
        "panel" => (IN_PANEL, 1, &["panelType"]),
        _ => return None,
    })
}

/// Everything that breaks a rule, or nothing.
pub(super) fn problems(document: &Value) -> Vec<String> {
    let mut found = Vec::new();
    if kind(document) != "doc" || document.get("version") != Some(&json!(1)) {
        found.push("not a document of version 1".into());
    }
    check(document, &mut found);
    found
}

fn check(node: &Value, found: &mut Vec<String>) {
    let name = kind(node);
    let Some((allowed, least, needed)) = rule(name) else {
        return;
    };
    for attribute in needed {
        if attr(node, attribute).is_none() {
            found.push(format!("{name} without {attribute}"));
        }
    }
    check_values(node, found);
    let content = match node.get("content") {
        None => &[],
        Some(Value::Array(content)) => content.as_slice(),
        Some(other) => {
            found.push(format!("the content of {name} is {other}"));
            &[]
        }
    };
    if content.len() < least {
        found.push(format!("{name} is empty"));
    }
    if name == "doc" && node.get("content").is_none() {
        found.push("doc without content".into());
    }
    for child in content {
        if !allowed.split_whitespace().any(|kind_| kind_ == kind(child)) {
            found.push(format!("{} in {name}", kind(child)));
        }
        if name == "codeBlock" && child.get("marks").is_some() {
            found.push("marks in codeBlock".into());
        }
        check(child, found);
    }
}

fn check_values(node: &Value, found: &mut Vec<String>) {
    let text = |name: &str| attr(node, name).and_then(Value::as_str);
    let number = |name: &str| attr(node, name).and_then(Value::as_u64);
    let fine = match kind(node) {
        "text" => {
            check_marks(node, found);
            let text = node.get("text").and_then(Value::as_str);
            text.is_some_and(|text| !text.is_empty())
        }
        "heading" => number("level").is_some_and(|level| (1..=6).contains(&level)),
        "taskItem" => text("localId").is_some() && matches!(text("state"), Some("TODO" | "DONE")),
        "taskList" => text("localId").is_some(),
        "orderedList" => attr(node, "order").is_none() || number("order").is_some(),
        "codeBlock" => attr(node, "language").is_none() || text("language").is_some(),
        _ => true,
    };
    if !fine {
        found.push(format!("wrong value in {node}"));
    }
}

fn check_marks(node: &Value, found: &mut Vec<String>) {
    let marks = node.get("marks").and_then(Value::as_array);
    let names: Vec<_> = marks.into_iter().flatten().map(kind).collect();
    let code = names.contains(&"code");
    for (at, name) in names.iter().enumerate() {
        let known = matches!(
            *name,
            "strong" | "em" | "strike" | "code" | "link" | "underline"
        );
        if !known || names[..at].contains(name) {
            found.push(format!("mark {name} in {node}"));
        }
        if code && !matches!(*name, "code" | "link") {
            found.push(format!("code together with {name}"));
        }
    }
    for link in marks.into_iter().flatten().filter(|m| kind(m) == "link") {
        let href = attr(link, "href").and_then(Value::as_str).unwrap_or("");
        let lower = href.to_lowercase();
        if !["http://", "https://", "mailto:"]
            .iter()
            .any(|s| lower.starts_with(s))
        {
            found.push(format!("link to {href:?}"));
        }
    }
}

#[test]
fn the_checker_sees_what_the_schema_forbids() {
    let doc = |node: Value| json!({"type":"doc","version":1,"content":[node]});
    let para = json!({"type":"paragraph","content":[{"type":"text","text":"a"}]});
    let heading = json!({"type":"heading","attrs":{"level":1}});
    let marked = |marks: Value| json!({"type":"paragraph","content":[{"type":"text","text":"a","marks":marks}]});
    assert_eq!(problems(&doc(para)), [] as [&str; 0]);
    for wrong in [
        json!({"type":"listItem","content":[]}),
        json!({"type":"bulletList","content":[]}),
        json!({"type":"bulletList","content":[{"type":"listItem","content":[heading]}]}),
        json!({"type":"blockquote","content":[heading]}),
        json!({"type":"taskList","content":[{"type":"taskItem","attrs":{"state":"TODO"}}]}),
        json!({"type":"paragraph","content":[{"type":"text","text":""}]}),
        json!({"type":"heading","attrs":{"level":7}}),
        marked(json!([{"type":"code"},{"type":"strong"}])),
        marked(json!([{"type":"em"},{"type":"em"}])),
        marked(json!([{"type":"link","attrs":{"href":"javascript:alert(1)"}}])),
    ] {
        assert_ne!(problems(&doc(wrong.clone())), [] as [&str; 0], "{wrong}");
    }
}
