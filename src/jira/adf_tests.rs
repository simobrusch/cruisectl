use serde_json::{Value, json};

use super::read;
use crate::domain::{Block, Span, SpanKind};

fn doc(content: &[Value]) -> Value {
    json!({ "version": 1, "type": "doc", "content": content })
}

fn text(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

fn node(kind: &str, content: &[Value]) -> Value {
    json!({ "type": kind, "content": content })
}

fn para(words: &str) -> Value {
    node("paragraph", &[text(words)])
}

fn span(text: &str) -> Span {
    Span {
        text: text.into(),
        ..Span::default()
    }
}

fn plain_block(words: &str) -> Block {
    Block::Paragraph(vec![span(words)])
}

fn item(depth: u8, marker: &str, words: &str) -> Block {
    Block::Item {
        depth,
        marker: marker.into(),
        spans: vec![span(words)],
    }
}

fn one(content: Value) -> Vec<Block> {
    read(&doc(&[content]))
}

/// The paragraph around one inline node, as its spans.
fn inline(content: Value) -> Vec<Span> {
    match one(node("paragraph", &[content])).as_slice() {
        [Block::Paragraph(spans)] => spans.clone(),
        other => panic!("not one paragraph: {other:?}"),
    }
}

fn shown(content: Value) -> String {
    inline(content).into_iter().map(|s| s.text).collect()
}

fn folded(title: &str, blocks: Vec<Block>) -> Block {
    Block::Expand {
        title: title.into(),
        blocks,
    }
}

#[test]
fn paragraphs_and_hard_breaks() {
    let content = node(
        "paragraph",
        &[text("one"), json!({"type":"hardBreak"}), text("two")],
    );
    assert_eq!(
        one(content),
        [Block::Paragraph(vec![span("one"), span("\n"), span("two")])]
    );
    assert_eq!(one(node("paragraph", &[])), []);
}

#[test]
fn headings_keep_their_level() {
    let heading =
        |level: Value| json!({"type":"heading","attrs":{"level":level},"content":[text("Plan")]});
    assert_eq!(
        one(heading(json!(3))),
        [Block::Heading(3, vec![span("Plan")])]
    );
    assert_eq!(
        one(heading(json!(99))),
        [Block::Heading(6, vec![span("Plan")])]
    );
    assert_eq!(
        one(heading(json!("x"))),
        [Block::Heading(1, vec![span("Plan")])]
    );
}

#[test]
fn marks_set_the_style() {
    let marked = json!({"type":"text","text":"x","marks":[
        {"type":"strong"},{"type":"em"},{"type":"code"},{"type":"strike"},{"type":"underline"},
        {"type":"link","attrs":{"href":"https://example.atlassian.net/a"}}]});
    let expected = Span {
        text: "x".into(),
        bold: true,
        italic: true,
        code: true,
        strike: true,
        link: Some("https://example.atlassian.net/a".into()),
        kind: SpanKind::Text,
    };
    assert_eq!(inline(marked), [expected]);
}

#[test]
fn only_web_addresses_become_links() {
    let link = |href: &str| {
        inline(json!({"type":"text","text":"x","marks":[{"type":"link","attrs":{"href":href}}]}))
    };
    assert_eq!(
        link("HTTP://example.com")[0].link.as_deref(),
        Some("HTTP://example.com")
    );
    for href in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "https://",
        "https://exa\u{1b}mple.com",
        "https://example.com/a b",
    ] {
        let words = format!("x ({})", href.replace('\u{1b}', ""));
        let shown: String = link(href).into_iter().map(|span| span.text).collect();
        assert_eq!(shown, words);
        assert!(link(href).iter().all(|span| span.link.is_none()));
    }
    for href in ["", "mailto:a@example.com", "/browse/PAY-1", "#top"] {
        assert_eq!(link(href), [span("x")], "{href:?}");
    }
}

#[test]
fn bullet_and_ordered_lists_nest() {
    let entry = |words: &str| node("listItem", &[para(words)]);
    let numbers = json!({"type":"orderedList","attrs":{"order":4},
        "content":[entry("four"), entry("five")]});
    let list = node(
        "bulletList",
        &[node("listItem", &[para("a"), numbers]), entry("b")],
    );
    assert_eq!(
        one(list),
        [
            item(0, "•", "a"),
            item(1, "4.", "four"),
            item(1, "5.", "five"),
            item(0, "•", "b"),
        ]
    );
}

#[test]
fn list_entries_with_several_parts() {
    let code = node("codeBlock", &[text("ls")]);
    let list = node(
        "bulletList",
        &[node("listItem", &[para("a"), para("more"), code])],
    );
    assert_eq!(
        one(list),
        [
            item(0, "•", "a"),
            item(0, "", "more"),
            Block::Code {
                language: None,
                text: "ls".into()
            },
        ]
    );
}

#[test]
fn task_and_decision_lists() {
    let task = |state: &str, words: &str| json!({"type":"taskItem","attrs":{"state":state},"content":[text(words)]});
    let block_task = json!({"type":"blockTaskItem","attrs":{"state":"DONE"},"content":[para("c")]});
    let tasks = node(
        "taskList",
        &[
            task("TODO", "a"),
            node("taskList", &[task("DONE", "b")]),
            block_task,
        ],
    );
    assert_eq!(
        one(tasks),
        [
            item(0, "[ ]", "a"),
            item(1, "[x]", "b"),
            item(0, "[x]", "c")
        ]
    );
    let decisions = node("decisionList", &[node("decisionItem", &[text("yes")])]);
    assert_eq!(one(decisions), [item(0, "→", "yes")]);
}

#[test]
fn code_blocks_keep_lines_and_indentation() {
    let code = json!({"type":"codeBlock","attrs":{"language":"rust"},
        "content":[text("fn a() {\r\n\tb();\n}")]});
    assert_eq!(
        one(code),
        [Block::Code {
            language: Some("rust".into()),
            text: "fn a() {\n    b();\n}".into()
        }]
    );
}

#[test]
fn quotes_panels_and_rules() {
    assert_eq!(
        one(node("blockquote", &[para("q")])),
        [Block::Quote(vec![plain_block("q")])]
    );
    let panel = json!({"type":"panel","attrs":{"panelType":"warning"},"content":[para("p")]});
    assert_eq!(
        one(panel),
        [Block::Panel {
            kind: "warning".into(),
            blocks: vec![plain_block("p")]
        }]
    );
    assert_eq!(one(json!({"type":"rule"})), [Block::Rule]);
}

#[test]
fn tables_become_rows_of_cells() {
    let cell = |kind: &str, content: &[Value]| node(kind, content);
    let list = node("bulletList", &[node("listItem", &[para("x")])]);
    let table = node(
        "table",
        &[
            node("tableRow", &[cell("tableHeader", &[para("h")])]),
            node(
                "tableRow",
                &[
                    cell("tableCell", &[para("a"), list]),
                    cell("tableCell", &[]),
                ],
            ),
        ],
    );
    assert_eq!(
        one(table),
        [Block::Table(vec![
            vec![vec![Span {
                bold: true,
                ..span("h")
            }]],
            vec![vec![span("a"), span("\n"), span("• "), span("x")], vec![]],
        ])]
    );
}

#[test]
fn mentions_emoji_dates_and_status() {
    let with = |kind: &str, attrs: Value| shown(json!({"type":kind,"attrs":attrs}));
    assert_eq!(with("mention", json!({"id":"1","text":"@Lena"})), "@Lena");
    assert_eq!(with("mention", json!({"id":"1","text":"Lena"})), "@Lena");
    assert_eq!(with("mention", json!({"id":"1"})), "@someone");
    let mention = json!({"type":"mention","attrs":{"id":"1","text":"@Lena"}});
    let line = node("paragraph", &[text("@Lena"), mention]);
    let blocks = read(&doc(&[line]));
    let [Block::Paragraph(spans)] = blocks.as_slice() else {
        panic!("{blocks:?}");
    };
    let mentions: Vec<_> = spans
        .iter()
        .map(|span| span.kind == SpanKind::Mention)
        .collect();
    assert_eq!(mentions, [false, true]);
    assert_eq!(
        with("emoji", json!({"shortName":":tada:","text":"🎉"})),
        "🎉"
    );
    assert_eq!(with("emoji", json!({"shortName":":tada:"})), ":tada:");
    assert_eq!(
        with("date", json!({"timestamp":"1798675200000"})),
        "2026-12-31"
    );
    assert_eq!(with("date", json!({"timestamp":"soon"})), "[date]");
    assert_eq!(
        with("date", json!({"timestamp":"9223372036854775807"})),
        "[date]"
    );
    assert_eq!(
        with("status", json!({"text":"In review","color":"blue"})),
        "[IN REVIEW]"
    );
    assert_eq!(
        with("placeholder", json!({"text":"Type here"})),
        "Type here"
    );
}

#[test]
fn cards_show_their_address() {
    let url = "https://example.atlassian.net/browse/PAY-1";
    let linked = Span {
        link: Some(url.into()),
        ..span(url)
    };
    for kind in ["blockCard", "embedCard"] {
        assert_eq!(
            one(json!({"type":kind,"attrs":{"url":url}})),
            [Block::Paragraph(vec![linked.clone()])]
        );
    }
    assert_eq!(
        inline(json!({"type":"inlineCard","attrs":{"url":url}})),
        std::slice::from_ref(&linked)
    );
    assert_eq!(
        inline(json!({"type":"inlineCard","attrs":{"data":{"url":url}}})),
        [linked]
    );
    assert_eq!(
        inline(json!({"type":"inlineCard","attrs":{"url":"file:///x"}})),
        [span("file:///x")]
    );
    assert_eq!(shown(json!({"type":"inlineCard","attrs":{}})), "[link]");
}

#[test]
fn media_is_named_not_shown() {
    let media = |kind: &str| json!({"type":"media","attrs":{"type":kind,"id":"1"}});
    let single = node(
        "mediaSingle",
        &[media("file"), node("caption", &[text("the form")])],
    );
    assert_eq!(
        one(single),
        [plain_block("[image]"), plain_block("the form")]
    );
    let group = node("mediaGroup", &[media("file"), media("file")]);
    assert_eq!(one(group), [plain_block("[file]"), plain_block("[file]")]);
    assert_eq!(one(media("external")), [plain_block("[image]")]);
    assert_eq!(one(media("link")), [plain_block("[file]")]);
    assert_eq!(
        shown(json!({"type":"mediaInline","attrs":{"type":"image"}})),
        "[image]"
    );
    assert_eq!(
        shown(json!({"type":"mediaInline","attrs":{"id":"1"}})),
        "[file]"
    );
}

#[test]
fn expands_layouts_and_sync_blocks_are_opened() {
    for kind in ["expand", "nestedExpand"] {
        let expand = json!({"type":kind,"attrs":{"title":"More"},"content":[para("in")]});
        assert_eq!(one(expand), [folded("More", vec![plain_block("in")])]);
    }
    let layout = node("layoutSection", &[node("layoutColumn", &[para("col")])]);
    assert_eq!(one(layout), [plain_block("col")]);
    assert_eq!(
        one(node("bodiedSyncBlock", &[para("s")])),
        [plain_block("s")]
    );
    assert_eq!(
        one(json!({"type":"syncBlock","attrs":{}})),
        [Block::Label("[synced block]".into())]
    );
}

#[test]
fn a_list_keeps_its_depth_inside_an_expand() {
    let inner = node("bulletList", &[node("listItem", &[para("b")])]);
    let expand = json!({"type":"expand","attrs":{"title":""},"content":[inner]});
    let list = node("bulletList", &[node("listItem", &[para("a"), expand])]);
    assert_eq!(
        one(list),
        [item(0, "•", "a"), folded("", vec![item(1, "•", "b")])]
    );
}

#[test]
fn extensions_show_their_text_or_their_name() {
    let macro_with = |kind: &str, attrs: Value| json!({"type":kind,"attrs":attrs});
    assert_eq!(
        one(macro_with("extension", json!({"text":"Chart"}))),
        [Block::Unknown("Chart".into())]
    );
    assert_eq!(
        one(macro_with("extension", json!({}))),
        [Block::Label("[extension]".into())]
    );
    assert_eq!(
        shown(macro_with("inlineExtension", json!({}))),
        "[extension]"
    );
    assert_eq!(
        one(node("bodiedExtension", &[para("body")])),
        [plain_block("body")]
    );
}

#[test]
fn unknown_types_give_the_text_inside() {
    let odd = node("hologram", &[para("first"), para("second")]);
    assert_eq!(one(odd), [Block::Unknown("first\nsecond".into())]);
    assert_eq!(shown(node("sparkle", &[text("a"), text("b")])), "ab");
}

#[path = "adf_criteria_aside_tests.rs"]
mod criteria_aside_cases;
#[path = "adf_criteria_tests.rs"]
mod criteria_cases;
#[path = "adf_criteria_group_tests.rs"]
mod criteria_group_cases;
#[path = "adf_criteria_remark_tests.rs"]
mod criteria_remark_cases;
#[path = "adf_criteria_scope_tests.rs"]
mod criteria_scope_cases;
#[path = "adf_criteria_section_tests.rs"]
mod criteria_section_cases;
#[path = "adf_criteria_unread_tests.rs"]
mod criteria_unread_cases;
#[path = "adf_input_tests.rs"]
mod input_cases;
#[path = "adf_scenario_tests.rs"]
mod scenario_cases;
#[path = "adf_scenario_form_tests.rs"]
mod scenario_form_cases;
#[path = "adf_scenario_limits_tests.rs"]
mod scenario_limit_cases;
#[path = "adf_story_tests.rs"]
mod story_cases;
#[path = "adf_unread_tests.rs"]
mod unread_cases;
