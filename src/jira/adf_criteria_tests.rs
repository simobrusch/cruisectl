use serde_json::{Value, json};

use super::{doc, node, one, para, text};
use crate::jira::adf::{criteria, read};

fn heading(words: &str) -> Value {
    json!({"type":"heading","attrs":{"level":2},"content":[text(words)]})
}

fn bullets(entries: &[&str]) -> Value {
    let entries: Vec<Value> = entries
        .iter()
        .map(|words| node("listItem", &[para(words)]))
        .collect();
    node("bulletList", &entries)
}

#[test]
fn criteria_in_english_under_a_heading() {
    let nested = node(
        "bulletList",
        &[
            node(
                "listItem",
                &[
                    para("Refunds work"),
                    para("also partly"),
                    bullets(&["in euros"]),
                ],
            ),
            node(
                "listItem",
                &[para("Lena gets a mail"), node("codeBlock", &[text("x")])],
            ),
            node("listItem", &[para("Logged")]),
        ],
    );
    let blocks = read(&doc(&[
        bullets(&["not this"]),
        heading("Acceptance Criteria:"),
        para("All of these:"),
        nested,
        para("after"),
        bullets(&["nor this"]),
    ]));
    assert_eq!(
        criteria(&blocks),
        [
            "Refunds work also partly",
            "in euros",
            "Lena gets a mail",
            "Logged",
            "nor this"
        ]
    );
}

#[test]
fn criteria_in_german_under_a_bold_line() {
    let bold = json!({"type":"text","text":"Akzeptanzkriterien","marks":[{"type":"strong"}]});
    let panel = node(
        "panel",
        &[node("paragraph", &[bold]), bullets(&["Jonas sieht es"])],
    );
    assert_eq!(criteria(&one(panel)), ["Jonas sieht es"]);
}

#[test]
fn no_criteria_without_a_list_in_the_section() {
    let none = |content: &[Value]| assert!(criteria(&read(&doc(content))).is_empty());
    none(&[
        heading("Acceptance criteria"),
        heading("Notes"),
        bullets(&["x"]),
    ]);
    none(&[heading("Acceptance criteria"), para("to be written")]);
    none(&[
        bold_line("Acceptance criteria"),
        bold_line("Notes"),
        bullets(&["x"]),
    ]);
    none(&[para("Acceptance criteria"), bullets(&["x"])]);
    none(&[bullets(&["x"])]);
}

fn bold_line(words: &str) -> Value {
    node(
        "paragraph",
        &[json!({"type":"text","text":words,"marks":[{"type":"strong"}]})],
    )
}

fn found(content: &[Value]) -> Vec<String> {
    criteria(&read(&doc(content)))
}

#[test]
fn blank_lines_are_not_titles() {
    for blank in [
        para("  "),
        node("paragraph", &[json!({"type":"hardBreak"})]),
    ] {
        for title in [heading, bold_line] {
            let content = [title("Acceptance criteria"), blank.clone(), bullets(&["a"])];
            assert_eq!(found(&content), ["a"], "{blank}");
        }
    }
}

#[test]
fn groups_under_the_heading_belong_to_it() {
    let expand = json!({"type":"expand","attrs":{"title":"Details"},"content":[bullets(&["c"])]});
    let deeper = json!({"type":"heading","attrs":{"level":3},"content":[text("Scenario 1")]});
    let content = [
        heading("Acceptance criteria"),
        bold_line("Must have"),
        bullets(&["a"]),
        deeper,
        bullets(&["b"]),
        expand,
        heading("Notes"),
        bullets(&["not this"]),
    ];
    assert_eq!(found(&content), ["a", "b", "c"]);
}

#[test]
fn a_bold_title_ends_at_any_heading() {
    let deeper = json!({"type":"heading","attrs":{"level":6},"content":[text("Notes")]});
    let content = [
        bold_line("Acceptance criteria"),
        bullets(&["a"]),
        deeper,
        bullets(&["not this"]),
    ];
    assert_eq!(found(&content), ["a"]);
}

#[test]
fn every_list_of_the_section_counts() {
    let content = [
        heading("Acceptance criteria"),
        bullets(&["a"]),
        node("codeBlock", &[text("x")]),
        bullets(&["b"]),
        para("and"),
        json!({"type":"rule"}),
        bullets(&["c"]),
    ];
    assert_eq!(found(&content), ["a", "b", "c"]);
}

#[test]
fn blocks_inside_an_entry_do_not_end_the_list() {
    let extension = json!({"type":"extension","attrs":{}});
    let quote = node("blockquote", &[para("said")]);
    for inside in [extension, quote] {
        let list = node(
            "bulletList",
            &[
                node("listItem", &[para("a"), inside]),
                node("listItem", &[para("b")]),
            ],
        );
        assert_eq!(found(&[heading("Acceptance criteria"), list]), ["a", "b"]);
    }
}

#[test]
fn a_further_paragraph_joins_its_own_entry() {
    let entry = node("listItem", &[para("a"), bullets(&["x"]), para("tail of a")]);
    let content = [heading("Acceptance criteria"), node("bulletList", &[entry])];
    assert_eq!(found(&content), ["a tail of a", "x"]);
}

fn frame(kind: &str, content: &[Value]) -> Value {
    node(kind, content)
}

fn expand(title: &str, content: &[Value]) -> Value {
    json!({"type":"expand","attrs":{"title":title},"content":content})
}

#[test]
fn many_paragraphs_of_one_entry_are_joined() {
    let mut parts = vec![para("a"); 5_000];
    parts.insert(1, para("  "));
    let list = node("bulletList", &[node("listItem", &parts)]);
    let joined = found(&[heading("Acceptance criteria"), list]);
    assert_eq!(joined, [vec!["a"; 5_000].join(" ")]);
}

#[test]
fn a_section_in_a_frame_with_a_list_ends_with_the_frame() {
    for kind in ["panel", "blockquote", "expand"] {
        let inside = [bold_line("Acceptance criteria"), bullets(&["a"])];
        let content = [frame(kind, &inside), para("Notes:"), bullets(&["outside"])];
        assert_eq!(found(&content), ["a"], "{kind}");
    }
}

#[test]
fn a_frame_with_only_the_title_is_left_again() {
    let title = frame("panel", &[bold_line("Acceptance criteria")]);
    assert_eq!(found(&[title.clone(), bullets(&["a"])]), ["a"]);
    // The next frame out holds the list, so it is the limit.
    let outer = frame("expand", &[title, bullets(&["a"])]);
    assert_eq!(found(&[outer, bullets(&["outside"])]), ["a"]);
}

#[test]
fn an_expand_can_be_the_title() {
    let inside = [bold_line("Must have"), bullets(&["a"]), bullets(&["b"])];
    let content = [
        expand("Akzeptanzkriterien:", &inside),
        bullets(&["outside"]),
    ];
    assert_eq!(found(&content), ["a", "b"]);
    let empty = [expand("Acceptance criteria", &[]), bullets(&["a"])];
    assert_eq!(found(&empty), ["a"]);
}

#[test]
fn an_expand_inside_a_section_gives_its_items() {
    for title in [heading, bold_line] {
        let content = [
            title("Acceptance criteria"),
            bullets(&["a"]),
            expand("Details", &[bullets(&["b"])]),
            bullets(&["c"]),
        ];
        assert_eq!(found(&content), ["a", "b", "c"]);
    }
}

#[test]
fn a_frame_around_a_named_expand_keeps_the_usual_end() {
    let panel = frame(
        "panel",
        &[
            expand("Acceptance criteria", &[]),
            bold_line("Notes"),
            bullets(&["NO"]),
        ],
    );
    assert!(found(&[panel]).is_empty());
}
