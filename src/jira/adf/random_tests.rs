//! Random documents and random Markdown. For a long run, set `RANDOM_CASES`,
//! for example to 5000.

use std::cell::Cell;

use fastrand::Rng;
use serde_json::{Value, json};

use super::sample_tests::{block, document, each_case, inline, list, words};
use super::schema_tests::problems;
use super::{from_markdown, open, read};
use crate::domain::{Block, Span};

#[test]
fn random_documents_come_back_the_same() {
    each_case(|rng| {
        let document = document(rng);
        let story = open(&document).expect("can be edited");
        assert_eq!(
            story.close(story.text()).as_ref(),
            Ok(&document),
            "{}",
            story.text()
        );
        let odd = |c: char| (c.is_control() && !matches!(c, '\n' | '\t')) || c == '\u{202e}';
        assert!(!story.text().contains(odd), "{:?}", story.text());
    });
}

/// An edit in one place leaves the blocks before and after it alone, and what
/// is written anew follows the schema.
#[test]
fn random_edits_keep_the_other_blocks() {
    each_case(|rng| {
        let document = document(rng);
        let story = open(&document).expect("can be edited");
        let gap = if story.text().trim_matches([' ', '\n']).is_empty() {
            "\n"
        } else {
            "\n\n"
        };
        let after = story
            .close(&format!("new{gap}{}", story.text()))
            .expect("can be closed");
        let before = document["content"].as_array().expect("a list");
        let after = after["content"].as_array().expect("a list");
        assert_eq!(
            after[after.len() - before.len()..],
            before[..],
            "{}",
            story.text()
        );
        // Any edit gives a result and never a panic.
        let at: usize = rng.usize(..=story.text().chars().count());
        let head: String = story.text().chars().take(at).collect();
        let tail: String = story.text().chars().skip(at).collect();
        let _ = story.close(&format!("{head}{}{tail}", words(rng, 3)));
    });
}

/// Each letter with its style, as our own reader of documents sees it.
fn letters(node: &Value) -> Vec<(char, [bool; 4])> {
    fn collect(block: &Block, out: &mut Vec<(char, [bool; 4])>) {
        let mut add = |spans: &[Span]| {
            for span in spans {
                let style = [span.bold, span.italic, span.strike, span.code];
                let letters = span.text.chars().filter(|c| !c.is_whitespace());
                out.extend(letters.map(|c| (c, style)));
            }
        };
        match block {
            Block::Paragraph(spans) | Block::Heading(_, spans) | Block::Item { spans, .. } => {
                add(spans);
            }
            Block::Code { text, .. } => add(&[Span {
                text: text.clone(),
                ..Span::default()
            }]),
            Block::Table(rows) => rows.iter().flatten().for_each(|cell| add(cell)),
            Block::Quote(blocks) => blocks.iter().for_each(|block| collect(block, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for block in read(node) {
        collect(&block, &mut out);
    }
    out
}

/// A copy of a block is written anew. Nothing of its text or style may change.
#[test]
fn random_blocks_keep_their_text_when_written_anew() {
    let written = Cell::new(0_u64);
    each_case(|rng| {
        let node = block(rng, 0);
        let story = open(&json!({"type":"doc","version":1,"content":[node]}));
        let story = story.expect("can be edited");
        if story.text().contains("{{") || story.text().trim().is_empty() {
            return;
        }
        let twice = format!("{0}\n---\n\n{0}", story.text());
        let after = story.close(&twice).expect("can be closed");
        assert_eq!(after["content"][0], node);
        let copy = json!({"type":"doc","version":1,
            "content":after["content"].as_array().map(|all| &all[2..])});
        assert_eq!(problems(&copy), [] as [&str; 0], "{}", story.text());
        assert_eq!(letters(&copy), letters(&node), "{}", story.text());
        written.set(written.get() + 1);
    });
    assert!(written.get() > 50, "only {} were compared", written.get());
}

/// The same without ids, which are new each time.
fn without_ids(node: &Value) -> Value {
    match node {
        Value::Array(all) => all.iter().map(without_ids).collect(),
        Value::Object(all) => {
            let kept = all.iter().filter(|(name, _)| *name != "localId");
            Value::Object(
                kept.map(|(name, value)| (name.clone(), without_ids(value)))
                    .collect(),
            )
        }
        other => other.clone(),
    }
}

/// What we write ourselves can be opened, and gives the same document again
/// when all of it is written anew.
#[test]
fn random_markdown_gives_a_valid_document() {
    each_case(|rng| {
        let markdown = words(rng, 40);
        let document = from_markdown(&markdown);
        assert_eq!(
            problems(&document),
            [] as [&str; 0],
            "{markdown:?}\n{document}"
        );
        let story = open(&document).expect("can be edited");
        assert_eq!(
            story.close(story.text()).as_ref(),
            Ok(&document),
            "{markdown:?}"
        );
        // Few lines are so odd that Markdown can't give them back.
        let held = placeholders(story.text());
        if held == 0 {
            let again = from_markdown(story.text());
            assert_eq!(without_ids(&again), without_ids(&document), "{markdown:?}");
        }
    });
}

fn placeholders(text: &str) -> usize {
    let kinds = [
        "paragraph",
        "heading",
        "list",
        "table",
        "quote",
        "code",
        "text",
    ];
    let count = |kind: &&str| text.matches(&format!("{{{{{kind} ")).count();
    kinds.iter().map(count).sum()
}

/// Any JSON: the parts of a document in places where they don't belong.
#[test]
fn random_json_never_panics() {
    fn any(rng: &mut Rng, depth: usize) -> Value {
        let end = if depth > 4 { 6 } else { 10 };
        match rng.u8(..end) {
            0 => json!(null),
            1 => json!(rng.i64(..)),
            2 => json!(words(rng, 3)),
            3 => inline(rng, depth),
            4 => json!([]),
            5 => json!({"type":rng.bool(),"text":words(rng, 1)}),
            6 => json!(list(rng, depth, any)),
            7 => block(rng, depth),
            _ => {
                let kinds = [
                    "paragraph",
                    "listItem",
                    "bulletList",
                    "taskList",
                    "table",
                    "tableRow",
                    "text",
                    "mention",
                    "blockquote",
                    "heading",
                    "expand",
                ];
                json!({"type":kinds[rng.usize(..kinds.len())],"attrs":any(rng, depth + 1),
                    "marks":any(rng, depth + 1),"content":any(rng, depth + 1)})
            }
        }
    }
    each_case(|rng| {
        let _ = open(&any(rng, 0));
        let document = json!({"type":"doc","content":list(rng, 0, any)});
        let story = open(&document).expect("can be edited");
        assert_eq!(story.close(story.text()), Ok(document), "{}", story.text());
    });
}
