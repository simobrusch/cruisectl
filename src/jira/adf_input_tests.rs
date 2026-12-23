use serde_json::{Value, json};

use super::{doc, node, one, para, plain_block, shown, span, text};
use crate::domain::samples;
use crate::domain::{Block, Span};
use crate::jira::adf::read;
use crate::protocol::{ToUi, read_frame, write_frame};

#[test]
fn broken_documents_give_what_is_readable() {
    for nothing in [
        json!(null),
        json!(7),
        json!(true),
        json!({}),
        json!([]),
        doc(&[]),
    ] {
        assert_eq!(read(&nothing), [], "{nothing}");
    }
    assert_eq!(read(&json!("plain")), [plain_block("plain")]);
    assert_eq!(read(&json!([para("a")])), [plain_block("a")]);
    assert_eq!(read(&text("bare")), [plain_block("bare")]);
    assert_eq!(read(&json!({"content":[para("a")]})), [plain_block("a")]);
    let broken = doc(&[
        json!(null),
        json!({"type":"paragraph","content":"no list"}),
        json!({"type":7,"content":[text("kept")]}),
        text("loose"),
        json!({"type":"text","text":5}),
        json!({"type":"bulletList","content":[text("no entry")]}),
        json!({"type":"table","content":[para("no row")]}),
        json!({"type":"paragraph","content":"bare words"}),
        json!({"type":"hologram","text":"own words","content":[para("inner words")]}),
        node(
            "paragraph",
            &[json!({"type":"sparkle","text":"own line","content":[text("x")]})],
        ),
        deep_expand("buried title"),
    ]);
    let all = format!("{:?}", read(&broken));
    for words in [
        "kept",
        "loose",
        "no entry",
        "no row",
        "bare words",
        "own words",
        "inner words",
        "own line",
        "buried title",
    ] {
        assert!(all.contains(words), "{words}: {all}");
    }
}

/// An expand below the last level that is read as it is.
fn deep_expand(title: &str) -> Value {
    let mut deep = json!({"type":"expand","attrs":{"title":title},"content":[para("x")]});
    for _ in 0..25 {
        deep = node("blockquote", &[deep]);
    }
    deep
}

#[test]
fn markers_and_line_breaks_in_cells_count_too() {
    let entries: Vec<Value> = (0..19_000)
        .map(|_| node("listItem", &[para("a")]))
        .collect();
    let list = node("bulletList", &entries);
    let cell = node("tableCell", &[list]);
    let blocks = one(node("table", &[node("tableRow", &[cell])]));
    let [Block::Table(rows), Block::Label(_)] = blocks.as_slice() else {
        panic!("not a cut table: {} blocks", blocks.len());
    };
    assert_eq!(rows[0][0].len(), 20_000);
}

#[test]
fn deep_nesting_does_not_crash() {
    for kind in [
        "blockquote",
        "bulletList",
        "listItem",
        "taskList",
        "table",
        "panel",
        "expand",
        "paragraph",
        "hologram",
    ] {
        let mut inner = para("bottom");
        // Far deeper than a parser lets through. Much more, and dropping the
        // input itself overflows the stack of a test.
        for _ in 0..1_000 {
            // Moved in, because `json!` would copy the whole tree.
            let mut outer = json!({ "type": kind });
            outer["content"] = Value::Array(vec![inner]);
            inner = outer;
        }
        let blocks = read(&inner);
        assert!(format!("{blocks:?}").contains("bottom"), "{kind}");
        let json = serde_json::to_string(&blocks).expect("can be sent");
        let back: Vec<Block> = serde_json::from_str(&json).expect("can be received");
        let again = serde_json::to_string(&back).expect("can be sent again");
        assert_eq!(again, json);
    }
}

#[test]
fn too_much_text_is_cut_and_said() {
    let words: Vec<Value> = (0..30_000).map(|_| text("a")).collect();
    let blocks = one(node("paragraph", &words));
    let [Block::Paragraph(spans), Block::Label(note)] = blocks.as_slice() else {
        panic!("unexpected: {} blocks", blocks.len());
    };
    assert_eq!(spans.len(), 20_000);
    assert!(note.contains("left out"));
    // Empty things count too.
    let rules: Vec<Value> = (0..30_000).map(|_| json!({"type":"rule"})).collect();
    assert_eq!(read(&doc(&rules)).len(), 20_001);
}

#[test]
fn escape_codes_never_reach_the_screen() {
    let bad = "a\u{1b}[31m\u{7}\u{202e}b";
    let document = doc(&[
        para(bad),
        json!({"type":"codeBlock","attrs":{"language":bad},"content":[text(bad)]}),
        json!({"type":"panel","attrs":{"panelType":bad},"content":[para(bad)]}),
        node(
            "paragraph",
            &[json!({"type":"mention","attrs":{"text":bad}})],
        ),
        node(
            "paragraph",
            &[json!({"type":"status","attrs":{"text":bad}})],
        ),
        node(
            "paragraph",
            &[json!({"type":"emoji","attrs":{"shortName":bad}})],
        ),
        json!({"type":"inlineCard","attrs":{"url":bad}}),
        json!({"type":"expand","attrs":{"title":bad},"content":[]}),
        node("hologram", &[text(bad)]),
    ]);
    let all = serde_json::to_string(&read(&document)).expect("can be sent");
    for code in ["\\u001b", "\\u0007", "\u{1b}", "\u{202e}"] {
        assert!(!all.contains(code), "{code:?} in {all}");
    }
    assert!(all.contains("a[31mb"));
}

#[test]
fn captions_keep_their_style_and_deep_lines_their_breaks() {
    let bold = json!({"type":"text","text":"form","marks":[{"type":"strong"}]});
    let single = node("mediaSingle", &[node("caption", &[bold])]);
    let styled = Span {
        bold: true,
        ..span("form")
    };
    assert_eq!(one(single), [Block::Paragraph(vec![styled])]);
    // The paragraph is at the last level that is still read as it is.
    let mut deep = node(
        "paragraph",
        &[text("a"), json!({"type":"hardBreak"}), text("b")],
    );
    for _ in 0..19 {
        deep = node("blockquote", &[deep]);
    }
    let blocks = format!("{:?}", one(deep));
    assert!(blocks.contains(r#"text: "\n""#), "{blocks}");
}

#[test]
fn empty_texts_count_as_missing() {
    let with = |kind: &str, attrs: Value| shown(json!({"type":kind,"attrs":attrs}));
    assert_eq!(with("mention", json!({"text":""})), "@someone");
    assert_eq!(
        with("emoji", json!({"text":"","shortName":":tada:"})),
        ":tada:"
    );
    assert_eq!(with("status", json!({"text":""})), "[STATUS]");
    assert_eq!(with("inlineExtension", json!({"text":""})), "[extension]");
    assert_eq!(
        one(json!({"type":"extension","attrs":{"text":""}})),
        [Block::Label("[extension]".into())]
    );
}

#[test]
fn a_card_without_an_address_is_still_a_link() {
    for attrs in [json!({"url":""}), json!({"url":"","data":{"url":""}})] {
        assert_eq!(
            shown(json!({"type":"inlineCard","attrs":attrs})),
            "[link]",
            "{attrs}"
        );
    }
}

#[test]
fn an_expand_in_a_cell_shows_its_title_and_content() {
    let expand = json!({"type":"nestedExpand","attrs":{"title":"More"},"content":[para("in")]});
    let cell = node("tableCell", &[para("a"), expand]);
    let title = Span {
        bold: true,
        ..span("More")
    };
    let lines = vec![span("a"), span("\n"), title, span("\n"), span("in")];
    assert_eq!(
        one(node("table", &[node("tableRow", &[cell])])),
        [Block::Table(vec![vec![lines]])]
    );
}

/// The reader of messages follows nesting only so far, and it would give up the
/// whole story. So nobody may raise the limit of this reader alone.
#[tokio::test]
async fn the_deepest_result_reaches_the_ui() {
    let nested = |kind: &str| {
        (0..200).fold(para("x"), |inner, _| {
            let attrs = json!({"title": "t", "panelType": "info"});
            json!({"type": kind, "attrs": attrs, "content": [inner]})
        })
    };
    for kind in ["blockquote", "panel", "expand", "nestedExpand"] {
        let blocks = read(&doc(&[nested(kind)]));
        let mut details = samples::details();
        details.comments[0].text.clone_from(&blocks);
        details.description = blocks;
        let sent = ToUi::Details {
            ask: 1,
            key: details.key.clone(),
            answer: Ok(Box::new(details)),
        };
        let mut wire = Vec::new();
        write_frame(&mut wire, &sent).await.expect("should write");

        let got = read_frame(&mut wire.as_slice()).await;

        assert_eq!(got.expect("should read"), Some(sent), "{kind}");
    }
}
