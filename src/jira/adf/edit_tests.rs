use serde_json::{Value, json};

use super::{Editable, NotEditable, open};
use crate::jira::adf::schema_tests::problems;

fn doc(content: &[Value]) -> Value {
    json!({"version":1,"type":"doc","content":content})
}

fn text(text: &str) -> Value {
    json!({"type":"text","text":text})
}

fn node(kind: &str, content: &[Value]) -> Value {
    json!({"type":kind,"content":content})
}

fn para(words: &str) -> Value {
    node("paragraph", &[text(words)])
}

/// A paragraph that Markdown would give back without its id.
fn known(words: &str, id: &str) -> Value {
    json!({"type":"paragraph","attrs":{"localId":id},"content":[text(words)]})
}

fn anna() -> Value {
    json!({"type":"mention","attrs":{"id":"id-1","text":"@Anna","accessLevel":""}})
}

fn panel(words: &str) -> Value {
    json!({"type":"panel","attrs":{"panelType":"note"},"content":[para(words)]})
}

fn task(id: &str, state: &str, words: &str) -> Value {
    json!({"type":"taskItem","attrs":{"localId":id,"state":state},"content":[text(words)]})
}

fn tasks(id: &str, items: &[Value]) -> Value {
    json!({"type":"taskList","attrs":{"localId":id},"content":items})
}

fn opened(content: &[Value]) -> Editable {
    open(&doc(content)).expect("can be edited")
}

/// The blocks after an edit that replaces one text.
fn edited(content: &[Value], from: &str, to: &str) -> Value {
    let story = opened(content);
    assert!(story.text().contains(from), "{from:?} in {}", story.text());
    closed(&story, &story.text().replacen(from, to, 1))
}

fn closed(story: &Editable, text: &str) -> Value {
    let document = story.close(text).expect("can be closed");
    assert_eq!(problems(&document), [] as [&str; 0], "{document}");
    document["content"].clone()
}

#[test]
fn ordinary_blocks_read_like_markdown() {
    let link = json!({"type":"text","text":"docs","marks":[
        {"type":"link","attrs":{"href":"https://example.com/a"}}]});
    let bare = json!({"type":"text","text":"https://example.com/a_b","marks":[
        {"type":"link","attrs":{"href":"https://example.com/a_b"}}]});
    let bold = json!({"type":"text","text":"Note: ","marks":[{"type":"strong"}]});
    let cell = |kind: &str, words: &str| node(kind, &[para(words)]);
    let story = opened(&[
        json!({"type":"heading","attrs":{"level":2},"content":[text("Goal")]}),
        node(
            "paragraph",
            &[
                bold,
                text("pay by card, see "),
                link,
                text(" or "),
                bare,
                text("."),
            ],
        ),
        node(
            "bulletList",
            &[
                node(
                    "listItem",
                    &[
                        para("[Team] snake_case, 3 * 4"),
                        node("bulletList", &[node("listItem", &[para("deeper")])]),
                    ],
                ),
                node("listItem", &[para("b")]),
            ],
        ),
        node(
            "orderedList",
            &[
                node("listItem", &[para("one")]),
                node("listItem", &[para("two")]),
            ],
        ),
        tasks("t", &[task("a", "TODO", "open"), task("b", "DONE", "done")]),
        json!({"type":"codeBlock","attrs":{"language":"sh"},"content":[text("ls *\n\tb")]}),
        node("blockquote", &[para("said"), para("twice")]),
        json!({"type":"rule"}),
        node(
            "table",
            &[
                node(
                    "tableRow",
                    &[cell("tableHeader", "A"), cell("tableHeader", "B")],
                ),
                node(
                    "tableRow",
                    &[cell("tableCell", "1"), cell("tableCell", "x|y")],
                ),
            ],
        ),
    ]);
    assert_eq!(
        story.text(),
        "## Goal

**Note:** pay by card, see [docs](https://example.com/a) or https://example.com/a_b.

- [Team] snake_case, 3 * 4
  - deeper
- b

1. one
2. two

- [ ] open
- [x] done

```sh
ls *
\tb
```

> said
>
> twice

---

| A | B |
| --- | --- |
| 1 | x\\|y |
"
    );
}

#[test]
fn untouched_blocks_keep_their_json() {
    let blocks = [
        known("a", "1"),
        known("b", "2"),
        known("a", "3"),
        panel("p"),
        known("c", "4"),
    ];
    assert_eq!(
        edited(&blocks, "b", "new"),
        json!([blocks[0], para("new"), blocks[2], blocks[3], blocks[4]])
    );
    let story = opened(&blocks);
    let panel_text = "{{panel 1: \"p\"}}";
    assert_eq!(story.text(), format!("a\n\nb\n\na\n\n{panel_text}\n\nc\n"));
    // Moved and removed.
    assert_eq!(
        closed(&story, &format!("c\n\n{panel_text}\n\na\n\nb\n\na\n")),
        json!([blocks[4], blocks[3], blocks[0], blocks[1], blocks[2]])
    );
    // Doubled: the copy is a new block.
    assert_eq!(
        closed(&story, &format!("b\n\nb\n\n{panel_text}")),
        json!([blocks[1], para("b"), blocks[3]])
    );
    // Other parts of the document stay too.
    let mut extra = doc(&blocks);
    extra["other"] = json!("kept");
    let story = open(&extra).expect("can be edited");
    assert_eq!(story.close("c").err().map(|p| p.missing.len()), Some(1));
    let after = story.close(&format!("c\n\n{panel_text}")).expect("closes");
    assert_eq!(after["other"], "kept");
}

#[test]
fn windows_line_ends_change_nothing() {
    let document = doc(&[known("a", "1"), known("b", "2")]);
    let story = open(&document).expect("can be edited");
    assert_eq!(
        story.close(&story.text().replace('\n', "\r\n")),
        Ok(document)
    );
}

#[test]
fn empty_paragraphs_are_blank_lines() {
    let empty = |id: &str| json!({"type":"paragraph","attrs":{"localId":id},"content":[]});
    let blocks = [
        empty("1"),
        para("a"),
        empty("2"),
        empty("3"),
        para("b"),
        empty("4"),
    ];
    let story = opened(&blocks);
    assert_eq!(story.text(), "\na\n\n\n\nb\n\n");
    assert_eq!(
        edited(&blocks, "b", "new"),
        json!([
            blocks[0],
            blocks[1],
            blocks[2],
            blocks[3],
            para("new"),
            blocks[5]
        ])
    );
    assert_eq!(closed(&story, "a\nb\n"), json!([para("a b")]));
    for nothing in [vec![], vec![empty("1")], vec![empty("1"), empty("2")]] {
        let story = opened(&nothing);
        assert_eq!(story.text(), "\n".repeat(nothing.len()));
        assert_eq!(closed(&story, story.text()), json!(nothing));
        assert_eq!(closed(&story, "x"), json!([para("x")]));
    }
}

#[test]
fn tasks_keep_their_ids() {
    let list = tasks(
        "list",
        &[
            task("1", "TODO", "a"),
            task("2", "TODO", "b"),
            task("3", "DONE", "c"),
        ],
    );
    let ids = |content: &Value| -> Vec<String> {
        let items = content[0]["content"].as_array().expect("a list");
        items
            .iter()
            .map(|item| item["attrs"]["localId"].as_str().expect("an id").into())
            .collect()
    };
    // Ticked, and one with a new text.
    let after = edited(
        std::slice::from_ref(&list),
        "- [ ] a\n- [ ] b",
        "- [x] a\n- [ ] new",
    );
    assert_eq!(ids(&after), ["1", "2", "3"]);
    assert_eq!(after[0]["attrs"]["localId"], "list");
    assert_eq!(after[0]["content"][0]["attrs"]["state"], "DONE");
    // Moved, with one more.
    let after = edited(
        &[list],
        "- [ ] a\n- [ ] b\n- [x] c",
        "- [x] c\n- [ ] new\n- [ ] a\n- [ ] b",
    );
    let ids = ids(&after);
    assert_eq!([&ids[0], &ids[2], &ids[3]], ["3", "1", "2"]);
    assert!(uuid::Uuid::parse_str(&ids[1]).is_ok(), "{ids:?}");
}

#[test]
fn neighboring_lists_stay_apart() {
    let list = |kind: &str, words: &str| node(kind, &[node("listItem", &[para(words)])]);
    let blocks = [
        list("bulletList", "a"),
        list("bulletList", "b"),
        tasks("t", &[task("1", "TODO", "c")]),
        list("orderedList", "d"),
        list("orderedList", "e"),
    ];
    let story = opened(&blocks);
    assert_eq!(story.text(), "- a\n\n* b\n\n- [ ] c\n\n1. d\n\n1) e\n");
    let after = edited(&blocks, "b", "new");
    assert_eq!(after[1], list("bulletList", "new"));
    assert_eq!(after[4], blocks[4]);
}

#[test]
fn styles_that_overlap_are_nested() {
    let marked = |words: &str, kinds: &[&str]| {
        let marks: Vec<_> = kinds.iter().map(|kind| json!({"type":kind})).collect();
        json!({"type":"text","text":words,"marks":marks})
    };
    let overlap = [
        marked("bold and ", &["strong"]),
        marked("both", &["strong", "em"]),
        marked(" and em", &["em"]),
    ];
    let story = opened(&[node("paragraph", &overlap)]);
    assert_eq!(story.text(), "**bold and *both*** *and em*\n");
    // Markdown can't end a style between a colon and a letter.
    let tight = [marked("Note:", &["strong"]), text("read this")];
    let story = opened(&[node("paragraph", &tight)]);
    assert_eq!(story.text(), "{{text 1: \"Note:\"}}read this\n");
}

#[test]
fn what_is_no_document_cannot_be_edited() {
    for wrong in [
        json!(null),
        json!(7),
        json!("text"),
        json!([]),
        json!({}),
        para("a"),
        json!({"type":"doc","version":1}),
        json!({"type":"doc","version":1,"content":"text"}),
    ] {
        assert_eq!(open(&wrong).err(), Some(NotEditable::NoDocument), "{wrong}");
    }
    let mut deep = para("bottom");
    for _ in 0..1_000 {
        let mut outer = json!({"type":"blockquote"});
        outer["content"] = Value::Array(vec![deep]);
        deep = outer;
    }
    let mut document = json!({"type":"doc","version":1});
    document["content"] = Value::Array(vec![deep]);
    assert_eq!(open(&document).err(), Some(NotEditable::TooDeep));
}

#[test]
fn deep_lists_can_be_edited() {
    // As deep as a parser lets through, and deeper than we follow.
    let mut deep = para("bottom");
    for _ in 0..30 {
        deep = node("bulletList", &[node("listItem", &[para("a"), deep])]);
    }
    let story = opened(&[deep.clone(), para("end")]);
    assert!(story.text().contains("{{list 1: "), "{}", story.text());
    let after = closed(&story, &story.text().replace("end", "new"));
    assert_eq!(after, json!([deep, para("new")]));
}

#[path = "edit_flat_table_tests.rs"]
mod flat_tables;
#[path = "edit_match_tests.rs"]
mod matching;
#[path = "edit_placeholder_tests.rs"]
mod placeholders;
#[path = "edit_random_tests.rs"]
mod random;
#[path = "edit_table_tests.rs"]
mod tables;
