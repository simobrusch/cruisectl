//! One word is changed, and the rest must stay as it was: with every type of
//! node, repeated blocks, and differences that only their JSON shows.

use fastrand::Rng;
use serde_json::{Map, json};

use super::*;
use crate::jira::adf::edit::joined;
use crate::jira::adf::node::kind;
use crate::jira::adf::placeholder::first_lookalike;
use crate::jira::adf::sample_tests::each_case;

fn marked(words: &str, mark: &Value) -> Value {
    json!({"type":"text","text":words,"marks":[mark]})
}

/// One of each type, with the word to change wherever Markdown shows text.
fn samples() -> Vec<Value> {
    let link = json!({"type":"link","attrs":{"href":"https://example.com/a"}});
    let inline = [
        text("word "),
        anna(),
        text(" "),
        json!({"type":"emoji","attrs":{"shortName":":a:"}}),
        text(" "),
        json!({"type":"date","attrs":{"timestamp":"0"}}),
        json!({"type":"status","attrs":{"text":"open","color":"red"}}),
        json!({"type":"inlineCard","attrs":{"url":"https://example.com/b"}}),
        json!({"type":"placeholder","attrs":{"text":"hint"}}),
        json!({"type":"inlineExtension","attrs":{"extensionType":"a","extensionKey":"b"}}),
        json!({"type":"mediaInline","attrs":{"id":"1","collection":""}}),
        json!({"type":"hardBreak"}),
        marked("word", &json!({"type":"underline"})),
        text(" "),
        marked("word", &json!({"type":"strong"})),
        text(" "),
        marked("word", &json!({"type":"em"})),
        text(" "),
        marked("word", &json!({"type":"strike"})),
        text(" "),
        marked("word", &json!({"type":"code"})),
        text(" "),
        marked("word", &link),
    ];
    let media = json!({"type":"media","attrs":{"type":"file","id":"1","collection":""}});
    let extension = json!({"type":"extension","attrs":{"extensionType":"a","extensionKey":"b"}});
    let single = node("mediaSingle", std::slice::from_ref(&media));
    let code = node("codeBlock", &[text("word  \n\t\n  word")]);
    let item = |inner: &[Value]| node("listItem", inner);
    let list = node(
        "bulletList",
        &[
            item(&[para("word"), code.clone(), single.clone()]),
            item(&[para("a word"), node("bulletList", &[item(&[para("word")])])]),
        ],
    );
    let numbers = json!({"type":"orderedList","attrs":{"order":3},
        "content":[item(&[para("word"), extension.clone()]), item(&[para("b")])]});
    let row = |kind: &str, inner: &Value| {
        node(
            "tableRow",
            &[
                node(kind, &[para("word")]),
                node(kind, std::slice::from_ref(inner)),
            ],
        )
    };
    let table = json!({"type":"table","attrs":{"layout":"center"},
        "content":[row("tableHeader", &para("b")), row("tableCell", &list)]});
    vec![
        para("word"),
        para("two word"),
        node("paragraph", &inline),
        json!({"type":"paragraph"}),
        json!({"type":"heading","attrs":{"level":2},"content":[text("word")]}),
        code.clone(),
        node("blockquote", &[para("word"), code]),
        list,
        numbers,
        tasks(
            "",
            &[
                task("", "TODO", "word"),
                task("", "DONE", "b"),
                task("", "TODO", "word"),
            ],
        ),
        table,
        panel("word"),
        json!({"type":"rule"}),
        json!({"type":"expand","attrs":{"title":"t"},"content":[para("word")]}),
        node("mediaGroup", &[media]),
        single,
        extension,
        json!({"type":"decisionList","attrs":{"localId":"d"},"content":[
            {"type":"decisionItem","attrs":{"localId":"e","state":"DECIDED"}}]}),
        json!({"type":"blockCard","attrs":{"url":"https://example.com/c"}}),
        json!({"type":"embedCard","attrs":{"url":"https://example.com/c","layout":"wide"}}),
        json!({"type":"bodiedExtension","attrs":{"extensionType":"a","extensionKey":"b"},
            "content":[para("word")]}),
        json!({"type":"syncBlock","attrs":{"resourceId":"r","localId":"s"}}),
        json!({"type":"bodiedSyncBlock","attrs":{"resourceId":"r","localId":"s"},
            "content":[para("word")]}),
        json!({"type":"layoutSection","content":[
            {"type":"layoutColumn","attrs":{"width":50},"content":[para("word")]},
            {"type":"layoutColumn","attrs":{"width":50},"content":[para("b")]}]}),
        json!({"type":"paragraph","marks":[{"type":"alignment","attrs":{"align":"end"}}],
            "content":[text("word")]}),
    ]
}

/// The node with an id of its own wherever the schema allows one.
fn with_ids(value: &Value, next: &mut u32) -> Value {
    const WITH_ID: [&str; 12] = [
        "paragraph",
        "heading",
        "codeBlock",
        "blockquote",
        "bulletList",
        "orderedList",
        "listItem",
        "taskList",
        "taskItem",
        "table",
        "panel",
        "mention",
    ];
    match value {
        Value::Array(all) => all.iter().map(|value| with_ids(value, next)).collect(),
        Value::Object(fields) => {
            let mut fields = fields.clone();
            if let Some(content) = fields.get("content") {
                let content = with_ids(content, next);
                fields.insert("content".into(), content);
            }
            if WITH_ID.contains(&kind(value)) {
                *next += 1;
                let attrs = fields.get("attrs").and_then(Value::as_object);
                let mut attrs = attrs.cloned().unwrap_or_default();
                attrs.insert("localId".into(), json!(format!("id-{next}")));
                fields.insert("attrs".into(), Value::Object(attrs));
            }
            Value::Object(fields)
        }
        other => other.clone(),
    }
}

/// Without the ids that an edited block loses. Tasks and tables keep theirs.
fn comparable(value: &Value) -> Value {
    match value {
        Value::Array(all) => all.iter().map(comparable).collect(),
        Value::Object(fields) => {
            let lost = !matches!(kind(value), "taskList" | "taskItem" | "table" | "mention");
            let mut out = Map::new();
            for (name, field) in fields {
                let field = match field {
                    Value::Object(attrs) if name == "attrs" && lost => {
                        let kept = attrs.iter().filter(|(name, _)| *name != "localId");
                        let kept: Map<_, _> = kept
                            .map(|(name, value)| (name.clone(), value.clone()))
                            .collect();
                        if kept.is_empty() {
                            continue;
                        }
                        Value::Object(kept)
                    }
                    field => comparable(field),
                };
                out.insert(name.clone(), field);
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// Where the word stands as text and not in a placeholder.
fn places(text: &str) -> Vec<usize> {
    let mut held = Vec::new();
    let mut start = 0;
    while let Some(range) = first_lookalike(&text[start..]) {
        held.push(start + range.start..start + range.end);
        start += range.end;
    }
    let all = text.match_indices("word").map(|(at, _)| at);
    all.filter(|at| !held.iter().any(|range| range.contains(at)))
        .collect()
}

fn story(rng: &mut Rng) -> Vec<Value> {
    let samples = samples();
    let few: Vec<_> = (0..rng.usize(1..5))
        .map(|_| rng.usize(..samples.len()))
        .collect();
    let mut next = 0;
    let count = rng.usize(1..12);
    (0..count)
        .map(|_| with_ids(&samples[few[rng.usize(..few.len())]], &mut next))
        .collect()
}

#[test]
fn one_changed_word_changes_one_block() {
    let edits = std::cell::Cell::new(0_u64);
    each_case(|rng| {
        let before = story(rng);
        let mut story = opened(&before);
        let at = rng.usize(..before.len());
        let places = places(&story.blocks[at].text);
        if places.is_empty() {
            return;
        }
        let place = places[rng.usize(..places.len())];
        story.blocks[at]
            .text
            .replace_range(place..place + 4, "other");
        let mut text = joined(&story.blocks);
        let original = opened(&before);
        let strips = rng.bool();
        if strips {
            let lines: Vec<_> = text.split('\n').map(str::trim_end).collect();
            text = lines.join("\n");
        }
        let after = closed(&original, &text);
        let after = after.as_array().expect("a list");
        assert_eq!(after.len(), before.len(), "{text}");
        for (nth, (before, after)) in before.iter().zip(after).enumerate() {
            if nth != at {
                assert_eq!(after, before, "block {nth} of\n{text}");
            } else if !strips {
                let (before, after) = (comparable(before), comparable(after));
                let restored = after.to_string().replacen("other", "word", 1);
                assert_eq!(restored, before.to_string(), "block {nth} of\n{text}");
            }
        }
        edits.set(edits.get() + 1);
    });
    assert!(edits.get() > 100, "only {} edits", edits.get());
}
