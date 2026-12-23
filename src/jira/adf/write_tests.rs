use serde_json::{Value, json};

use super::from_markdown;
use crate::jira::adf::schema_tests::problems;

fn text(text: &str) -> Value {
    json!({"type":"text","text":text})
}

fn marked(words: &str, marks: &[&str]) -> Value {
    let marks: Vec<_> = marks.iter().map(|kind| json!({"type":kind})).collect();
    json!({"type":"text","text":words,"marks":marks})
}

fn linked(words: &str, href: &str) -> Value {
    json!({"type":"text","text":words,"marks":[{"type":"link","attrs":{"href":href}}]})
}

fn node(kind: &str, content: impl Into<Value>) -> Value {
    let content: Value = content.into();
    json!({"type":kind,"content":content})
}

fn para(words: &str) -> Value {
    node("paragraph", json!([text(words)]))
}

fn heading(level: u8, words: &str) -> Value {
    json!({"type":"heading","attrs":{"level":level},"content":[text(words)]})
}

fn bullets(entries: &[Value]) -> Value {
    let items: Vec<_> = entries
        .iter()
        .map(|e| node("listItem", e.clone()))
        .collect();
    node("bulletList", json!(items))
}

/// The content of the document, after a look at the schema.
fn written(markdown: &str) -> Value {
    let document = from_markdown(markdown);
    let found = problems(&document);
    assert!(found.is_empty(), "{markdown:?}: {found:?} in {document}");
    document["content"].clone()
}

/// The content of the only paragraph.
fn line(markdown: &str) -> Value {
    let content = written(markdown);
    assert_eq!(content.as_array().map(Vec::len), Some(1), "{content}");
    assert_eq!(content[0]["type"], "paragraph");
    content[0]["content"].clone()
}

#[test]
fn every_supported_block_follows_the_schema() {
    assert_eq!(written(""), json!([]));
    assert_eq!(
        written("one\ntwo\n\nthree"),
        json!([para("one two"), para("three")])
    );
    assert_eq!(written("## Plan"), json!([heading(2, "Plan")]));
    assert_eq!(written("---"), json!([{"type":"rule"}]));
    assert_eq!(
        written("- a\n  - b\n- c"),
        json!([bullets(&[
            json!([para("a"), bullets(&[json!([para("b")])])]),
            json!([para("c")])
        ])])
    );
    assert_eq!(
        written("4. a\n5. b"),
        json!([{"type":"orderedList","attrs":{"order":4},"content":[
            node("listItem", json!([para("a")])), node("listItem", json!([para("b")]))]}])
    );
    assert_eq!(
        written("```rust\nfn a() {}\n\n\tb\n```"),
        json!([{"type":"codeBlock","attrs":{"language":"rust"},
            "content":[text("fn a() {}\n\n\tb")]}])
    );
    assert_eq!(written("```\n```"), json!([{"type":"codeBlock"}]));
    assert_eq!(
        written("> a"),
        json!([node("blockquote", json!([para("a")]))])
    );
    assert_eq!(
        written("| A | B |\n| --- | --- |\n| 1 | |"),
        json!([node(
            "table",
            json!([
                node(
                    "tableRow",
                    json!([
                        node("tableHeader", json!([para("A")])),
                        node("tableHeader", json!([para("B")]))
                    ])
                ),
                node(
                    "tableRow",
                    json!([
                        node("tableCell", json!([para("1")])),
                        node("tableCell", json!([{"type":"paragraph"}]))
                    ])
                )
            ])
        )])
    );
    assert_eq!(
        written("-"),
        json!([bullets(&[json!([{"type":"paragraph"}])])])
    );
}

#[test]
fn tasks_get_their_own_ids() {
    let content = written("- [ ] a\n- [x] b\n  - [ ] c\n- d\n- [ ]");
    let list = &content[0]["content"];
    assert_eq!(content[0]["type"], "taskList");
    assert_eq!(list[0]["content"], json!([text("a")]));
    assert_eq!(list[0]["attrs"]["state"], "TODO");
    assert_eq!(list[1]["attrs"]["state"], "DONE");
    assert_eq!(list[2]["type"], "taskList");
    assert_ne!(list[0]["attrs"]["localId"], list[1]["attrs"]["localId"]);
    assert_eq!(content[1], bullets(&[json!([para("d")])]));
    assert_eq!(content[2]["content"][0]["type"], "taskItem");
    assert_eq!(content[2]["content"][0].get("content"), None);
}

#[test]
fn marks_are_combined_as_jira_allows() {
    assert_eq!(
        line("a **b *c*** ~~d~~ `e` **`f`**"),
        json!([
            text("a "),
            marked("b ", &["strong"]),
            marked("c", &["strong", "em"]),
            text(" "),
            marked("d", &["strike"]),
            text(" "),
            marked("e", &["code"]),
            text(" "),
            marked("f", &["code"])
        ])
    );
    assert_eq!(
        line("a\\\nb  \nc"),
        json!([
        text("a"), {"type":"hardBreak"}, text("b"), {"type":"hardBreak"}, text("c")])
    );
}

#[test]
fn only_web_and_mail_addresses_become_links() {
    assert_eq!(
        line("[a](https://example.com/b)"),
        json!([linked("a", "https://example.com/b")])
    );
    assert_eq!(
        line("<a@example.com>"),
        json!([linked("a@example.com", "mailto:a@example.com")])
    );
    assert_eq!(
        line("See https://example.com/a_b(c). Or (http://example.com)!"),
        json!([
            text("See "),
            linked("https://example.com/a_b(c)", "https://example.com/a_b(c)"),
            text(". Or ("),
            linked("http://example.com", "http://example.com"),
            text(")!")
        ])
    );
    assert_eq!(
        line("![pic](https://example.com/a.png)"),
        json!([linked("pic", "https://example.com/a.png")])
    );
    assert_eq!(
        line("[](https://example.com)"),
        json!([linked("https://example.com", "https://example.com")])
    );
    for same in [
        "[a](javascript:alert)",
        "[a](/browse/PAY-1)",
        "![a](file:///x)",
        "<foo:bar>",
        "`https://example.com`x",
        "xhttps://example.com",
        "https://",
        "[a]: javascript:b",
        "[a]: https",
    ] {
        let shown: String = line(same)
            .as_array()
            .into_iter()
            .flatten()
            .map(|node| {
                assert!(!node.to_string().contains("\"link\""), "{node}");
                node["text"].as_str().unwrap_or_default().to_string()
            })
            .collect();
        assert_eq!(shown, same.replace('`', ""));
    }
}

#[test]
fn nothing_beside_a_language_or_in_a_wide_row_is_dropped() {
    assert_eq!(
        written("```rust  title=\"a b\"\nx\n```"),
        json!([{"type":"codeBlock","attrs":{"language":"rust  title=\"a b\""},
            "content":[text("x")]}])
    );
    // A new document has nobody to ask, so the last cell takes the rest.
    let table = &written(
        "| A | B |\n| --- | --- |\n| 1 | *2* \\| 3 | 4 | | 5 |\n| 6 | | 7 |\n| 8 |",
    )[0]["content"];
    let cell = |row: usize, at: usize| table[row]["content"][at]["content"][0].clone();
    assert_eq!(table[0]["content"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        cell(1, 1)["content"],
        json!([marked("2", &["em"]), text(" | 3 4 5")])
    );
    assert_eq!(cell(2, 1), para("7"));
    assert_eq!(cell(3, 1), json!({"type":"paragraph"}));
}

#[test]
fn a_definition_of_a_link_stays_visible() {
    assert_eq!(
        written(
            "[a]: one\n[a]: two\n\nsee [a]\n\n> [b]: three\n\n```\n[c]: four\n```\n\n- [d]: five"
        ),
        json!([
            para("[a]: one [a]: two"),
            para("see [a]"),
            node("blockquote", json!([para("[b]: three")])),
            {"type":"codeBlock","content":[text("[c]: four")]},
            bullets(&[json!([para("[d]: five")])])
        ])
    );
}

#[test]
fn a_rule_in_a_list_divides_its_text() {
    assert_eq!(
        written("- a\n  ***\n  b"),
        json!([
            bullets(&[json!([para("a")])]),
            {"type":"rule"},
            para("b")
        ])
    );
}

#[test]
fn a_heading_in_a_list_is_lifted_out() {
    assert_eq!(
        written("- a\n- b\n\n  # Title\n\n  under it\n- c"),
        json!([
            bullets(&[json!([para("a")]), json!([para("b")])]),
            heading(1, "Title"),
            para("under it"),
            bullets(&[json!([para("c")])])
        ])
    );
    // The numbers go on behind it.
    let numbers = written("1. a\n\n   ---\n2. b");
    assert_eq!(numbers[1]["type"], "rule");
    assert_eq!(numbers[2]["attrs"]["order"], 2);
    // Out of two lists.
    let content = written("- a\n  - # Deep");
    assert_eq!(
        content,
        json!([bullets(&[json!([para("a")])]), heading(1, "Deep")])
    );
}

#[test]
fn a_quote_holds_only_what_it_may() {
    let content = written("> # Title `x`\n>\n> > inner\n>\n> ---\n>\n> - [ ] task\n>\n> end");
    let title = json!([
        marked("Title", &["strong"]),
        text(" "),
        marked("x", &["code"])
    ]);
    assert_eq!(
        content[0],
        node(
            "blockquote",
            json!([node("paragraph", title), para("inner")])
        )
    );
    assert_eq!(content[1], json!({"type":"rule"}));
    assert_eq!(content[2]["type"], "taskList");
    assert_eq!(content[3], node("blockquote", json!([para("end")])));
    // Also in a list, and what becomes bold is one text with what was.
    let line = node("paragraph", json!([marked("a b", &["strong"])]));
    assert_eq!(
        written("> - # a **b**"),
        json!([node("blockquote", json!([bullets(&[json!([line])])]))])
    );
}

#[test]
fn html_stays_visible_text() {
    assert_eq!(line("a <b>c</b> &amp; d"), json!([text("a <b>c</b> & d")]));
    assert_eq!(
        written("<div>\n<p>x</p>\n</div>\n\n<!-- note -->"),
        json!([
            node(
                "paragraph",
                json!([
                text("<div>"), {"type":"hardBreak"}, text("<p>x</p>"), {"type":"hardBreak"},
                text("</div>")])
            ),
            para("<!-- note -->")
        ])
    );
}

#[test]
fn control_characters_are_left_out() {
    assert_eq!(
        line("a\u{1b}[31m\u{202e}b\r\nc\u{0}"),
        json!([text("a[31mb c")])
    );
}

#[test]
fn very_deep_markdown_is_cut_flat() {
    for start in [">", "- ", "1. ", "> - "] {
        let document = from_markdown(&format!("{}bottom", start.repeat(5_000)));
        assert!(problems(&document).is_empty());
        let json = serde_json::to_string(&document).expect("can be sent");
        assert!(json.contains("bottom"));
        serde_json::from_str::<Value>(&json).expect("not too deep to read again");
    }
}
