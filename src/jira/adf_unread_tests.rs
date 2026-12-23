//! Parts that can't be read leave a trace.

use serde_json::{Value, json};

use super::{doc, inline, node, one, para, shown, text};
use crate::domain::{Block, Missing, SpanKind};
use crate::jira::adf::read;

fn part(kind: &str) -> Value {
    json!({"type":kind,"attrs":{"id":"1"}})
}

fn label(missing: Missing) -> Block {
    Block::Label(missing.label().into())
}

#[test]
fn a_block_of_an_unknown_kind_has_a_label() {
    assert_eq!(one(part("hologram")), [label(Missing::Unknown)]);
    assert_eq!(
        one(node("hologram", &[part("sparkle")])),
        [label(Missing::Unknown)]
    );
    assert_eq!(
        one(node("bodiedSyncBlock", &[])),
        [label(Missing::SyncedBlock)]
    );
    assert_eq!(
        one(node("bodiedExtension", &[])),
        [label(Missing::Extension)]
    );
    // Nothing is missing here.
    for empty in [part("paragraph"), part("tableRow"), json!(null), json!({})] {
        assert_eq!(read(&doc(&[empty])), []);
    }
}

#[test]
fn a_piece_of_a_line_says_what_it_is() {
    for (node, words, missing) in [
        (part("sparkle"), "[unknown content]", Missing::Unknown),
        (part("inlineExtension"), "[extension]", Missing::Extension),
        (part("syncBlock"), "[synced block]", Missing::SyncedBlock),
        (
            json!({"type":"sparkle","text":"own"}),
            "own",
            Missing::Unknown,
        ),
        (
            json!({"type":"inlineExtension","attrs":{"text":"Chart"}}),
            "Chart",
            Missing::Extension,
        ),
    ] {
        let spans = inline(node);
        assert_eq!(spans[0].text, words);
        assert_eq!(spans[0].kind, SpanKind::Missing(missing));
    }
    // Somebody can write this too.
    assert_eq!(inline(text("[extension]"))[0].kind, SpanKind::Text);
}

#[test]
fn a_cell_or_an_entry_does_not_hide_it() {
    let cell = node(
        "tableCell",
        &[para("a"), part("syncBlock"), part("hologram")],
    );
    let blocks = one(node("table", &[node("tableRow", &[cell])]));
    let [Block::Table(rows)] = blocks.as_slice() else {
        panic!("{blocks:?}");
    };
    let kinds: Vec<_> = rows[0][0].iter().map(|span| span.kind).collect();
    let missing = |kind| SpanKind::Missing(kind);
    assert!(kinds.contains(&missing(Missing::SyncedBlock)), "{kinds:?}");
    assert!(kinds.contains(&missing(Missing::Unknown)), "{kinds:?}");

    let list = node(
        "bulletList",
        &[node("listItem", &[para("a"), part("hologram")])],
    );
    assert!(one(list).contains(&label(Missing::Unknown)));
}

#[test]
fn it_is_found_below_the_deepest_level() {
    for kind in ["blockquote", "bulletList"] {
        let mut deep = part("syncBlock");
        for _ in 0..30 {
            deep = node(kind, &[deep]);
        }
        let all = format!("{:?}", one(deep));
        assert!(all.contains("[unknown content]"), "{all}");
    }
}

#[test]
fn small_signs_are_not_lost() {
    let mark = |words: &str, form: &str| {
        shown(json!({"type":"text","text":words,"marks":[
            {"type":"subsup","attrs":{"type":form}}]}))
    };
    assert_eq!(mark("2", "sup"), "^2");
    assert_eq!(mark("2", "sub"), "_2");
}

#[test]
fn a_link_that_is_not_opened_shows_its_address() {
    let link = |words: &str, href: &str, bold: bool| {
        let mut marks = vec![json!({"type":"link","attrs":{"href":href}})];
        marks.extend(bold.then(|| json!({"type":"strong"})));
        json!({"type":"text","text":words,"marks":marks})
    };
    assert_eq!(
        shown(link("the design", "file://share/a.pdf", false)),
        "the design (file://share/a.pdf)"
    );
    assert_eq!(shown(link("#top", "#top", false)), "#top");
    assert_eq!(shown(link("web", "https://docs.example", false)), "web");
    let pieces = [
        link("the ", "file://a", false),
        link("design", "file://a", true),
        text(" too"),
    ];
    let blocks = one(node("paragraph", &pieces));
    let [Block::Paragraph(spans)] = blocks.as_slice() else {
        panic!("{blocks:?}");
    };
    let all: String = spans.iter().map(|span| span.text.as_str()).collect();
    assert_eq!(all, "the design (file://a) too");
}

fn linked(words: &str, href: &str) -> String {
    let marks = json!([{"type":"link","attrs":{"href":href}}]);
    shown(json!({"type":"text","text":words,"marks":marks}))
}

#[test]
fn an_address_that_tells_nothing_new_is_left_out() {
    for (words, href) in [
        ("lena@x.example", "mailto:lena@x.example"),
        ("Write to us", "MAILTO:lena@x.example"),
        ("+41 1", "tel:+411"),
        ("file://share/a", "file://share/a"),
        ("the plan", "/wiki/spaces/SHOP"),
        ("the plan", "#Plan"),
    ] {
        assert_eq!(linked(words, href), words);
    }
    assert_eq!(linked("us", "tel:+411"), "us (tel:+411)");
    assert_eq!(linked("us", "//other.example"), "us (//other.example)");
    let marks = |words: &str| {
        let marks = json!([{"type":"link","attrs":{"href":"file://share"}}]);
        json!({"type":"text","text":words,"marks":marks})
    };
    let blocks = one(node("paragraph", &[marks("file:"), marks("//share")]));
    assert_eq!(crate::domain::plain(&blocks), "file://share");
}

#[test]
fn an_address_is_one_short_line() {
    let faked = linked("plan", "file://a)\n\nAcceptance criteria:\nVisa works\n(");
    assert!(!faked.contains('\n'), "{faked}");
    let long = linked("plan", &format!("file://{}", "a\n".repeat(5_000)));
    assert!(long.ends_with("…)"), "{long}");
    assert_eq!(long.chars().count(), "plan ()".len() + 200);
    let card = shown(json!({"type":"inlineCard","attrs":{"url":"x\ny".repeat(200)}}));
    assert!(
        !card.contains('\n') && card.chars().count() == 200,
        "{card}"
    );
}

fn has_missing(content: Value) -> bool {
    !crate::domain::missing(&read(&doc(&[content]))).is_empty()
}

#[test]
fn an_unknown_part_leaves_a_trace_at_any_place() {
    let odd = || node("hologram", &[para("first"), para("second")]);
    let list = node("bulletList", &[odd()]);
    assert!(format!("{:?}", one(list.clone())).contains("second"));
    assert!(has_missing(list));
    assert!(has_missing(node("taskList", &[part("hologram")])));
    assert!(has_missing(node(
        "codeBlock",
        &[text("a"), part("hologram")]
    )));
    let below = json!({"type":"text","text":"a","content":[part("syncBlock")]});
    assert!(has_missing(node("paragraph", &[below])));
    assert!(!has_missing(node(
        "bulletList",
        &[text("a"), node("listItem", &[para("b")])]
    )));
    assert!(!has_missing(node("codeBlock", &[text("a")])));
}
