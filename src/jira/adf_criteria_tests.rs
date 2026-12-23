use serde_json::{Value, json};

use super::{doc, node, one, para, text};
use crate::jira::adf::{criteria, from_markdown, read};
use crate::story_draft::{Draft, Sources, Template};

pub(super) fn heading(words: &str) -> Value {
    json!({"type":"heading","attrs":{"level":2},"content":[text(words)]})
}

pub(super) fn bullets(entries: &[&str]) -> Value {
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
fn no_criteria_without_anything_in_the_section() {
    let none = |content: &[Value]| assert!(criteria(&read(&doc(content))).is_empty());
    none(&[
        heading("Acceptance criteria"),
        heading("Notes"),
        bullets(&["x"]),
    ]);
    none(&[heading("Acceptance criteria"), para("[image]"), para(" ")]);
    none(&[
        bold_line("Acceptance criteria"),
        bold_line("Notes"),
        bullets(&["x"]),
    ]);
    none(&[para("Acceptance criteria"), bullets(&["x"])]);
    none(&[bullets(&["x"])]);
}

pub(super) fn bold_line(words: &str) -> Value {
    node(
        "paragraph",
        &[json!({"type":"text","text":words,"marks":[{"type":"strong"}]})],
    )
}

pub(super) fn found(content: &[Value]) -> Vec<String> {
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

pub(super) fn expand(title: &str, content: &[Value]) -> Value {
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

#[test]
fn many_titles_start_the_criteria() {
    let titles = [
        "ACCEPTANCE CRITERIA",
        "Acceptance criterion",
        "AC",
        "AC (draft):",
        "Acceptance criteria: [v2]",
        " Acceptance\u{a0}criteria : ",
        "Done when",
        "Akzeptanzkriterien",
        "Abnahmekriterien",
        "Erledigt wenn",
        "What should happen",
        "Expected behavior",
        "Expected behaviour",
        "Expected result:",
        "Erwartetes Verhalten",
        "Akzeptanzkriterium",
        "Expected results",
        "Acceptance criteria / DoD",
        "✅ Acceptance criteria",
        "3. Acceptance criteria",
    ];
    for words in titles {
        for title in [heading, bold_line] {
            assert_eq!(found(&[title(words), bullets(&["a"])]), ["a"], "{words}");
        }
    }
    for words in ["(AC)", "Account", "AC / DC", "What should happen next"] {
        assert!(
            found(&[heading(words), bullets(&["a"])]).is_empty(),
            "{words}"
        );
    }
}

#[test]
fn the_most_exact_title_with_criteria_wins() {
    let content = [
        heading("Expected behavior"),
        bullets(&["happens"]),
        heading("Definition of done"),
        bullets(&["tested"]),
        heading("Done when"),
        bullets(&["paid"]),
        heading("AC"),
        heading("Acceptance criteria"),
        bullets(&["a"]),
    ];
    assert_eq!(found(&content), ["a"]);
    assert!(found(&content[..7]).is_empty());
    assert_eq!(found(&content[..6]), ["paid"]);
    assert_eq!(found(&content[..4]), ["happens"]);
}

#[test]
fn each_paragraph_is_a_criterion() {
    let content = [
        heading("Acceptance criteria"),
        para("Visa works"),
        para("Amex works"),
        node("panel", &[para("Refunds work")]),
        node("blockquote", &[para("We lost 40 payments.")]),
        heading("Notes"),
        para("not this"),
    ];
    assert_eq!(
        found(&content),
        ["Visa works", "Amex works", "Refunds work"]
    );
}

pub(super) fn row(kind: &str, cells: &[&str]) -> Value {
    let cells: Vec<_> = cells
        .iter()
        .map(|words| node(kind, &[para(words)]))
        .collect();
    node("tableRow", &cells)
}

#[test]
fn each_row_of_a_table_is_a_criterion() {
    let head = row("tableHeader", &["No.", "Criterion"]);
    let named = node(
        "tableRow",
        &[
            node("tableHeader", &[para("2")]),
            node("tableCell", &[para("Amex works")]),
        ],
    );
    let rows = [
        row("tableCell", &["1", "Visa works"]),
        named,
        row("tableCell", &["", " "]),
    ];
    let with_head = node("table", &[&[head][..], &rows].concat());
    for table in [with_head, node("table", &rows)] {
        let content = [heading("AC"), table];
        assert_eq!(found(&content), ["1 | Visa works", "2 | Amex works"]);
    }
}

fn struck(words: &str) -> Value {
    json!({"type":"text","text":words,"marks":[{"type":"strike"}]})
}

#[test]
fn what_is_struck_out_is_no_criterion() {
    let entry = |inside: Value| node("listItem", &[inside]);
    let list = node(
        "bulletList",
        &[
            entry(node("paragraph", &[struck("Diners works"), text(" ")])),
            entry(node(
                "paragraph",
                &[text("Visa "), struck("and Amex"), text(" works")],
            )),
        ],
    );
    let table = node(
        "table",
        &[node(
            "tableRow",
            &[
                node("tableCell", &[node("paragraph", &[struck("1")])]),
                node("tableCell", &[node("paragraph", &[struck("Slow")])]),
            ],
        )],
    );
    let gone = node("paragraph", &[struck("Never")]);
    let content = [heading("AC"), list, table, gone];
    assert_eq!(found(&content), ["Visa ~~and Amex~~ works"]);
}

#[test]
fn a_link_in_a_criterion_keeps_its_target() {
    let link = json!({"type":"text","text":"the design","marks":[
        {"type":"link","attrs":{"href":"https://docs.example/1"}}]});
    let content = [heading("AC"), node("paragraph", &[text("As in "), link])];
    assert_eq!(
        found(&content),
        ["As in the design (https://docs.example/1)"]
    );
}

/// Each template that comes with cruisectl, after somebody filled it in.
#[test]
fn the_included_templates_have_criteria() {
    let filled = |kind: &str, blank: &str, words: &str| {
        let (template, _) = Template::load(kind, &Sources::default());
        let mut draft = Draft::new("PAY", kind, &template);
        assert!(draft.text.contains(blank), "{}", draft.text);
        draft.text = draft.text.replacen(blank, words, 1);
        let text = draft.text_to_send().expect("a text");
        criteria(&read(&from_markdown(&text)))
    };
    let hint = "<!-- What did you expect instead? -->";
    for (kind, blank, words) in [
        ("Story", "- [ ]", "- [ ] Visa works"),
        ("Task", "- [ ]", "- [ ] Visa works"),
        ("Bug", hint, "Visa works"),
    ] {
        assert_eq!(filled(kind, blank, words), ["Visa works"], "{kind}");
        assert!(filled(kind, blank, blank).is_empty(), "{kind}");
    }
}
