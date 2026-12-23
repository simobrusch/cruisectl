//! Makes random documents and random Markdown.

use fastrand::Rng;
use serde_json::{Value, json};

const SEED: u64 = 0x1a2b_3c4d_5e6f_7081;
const CASES: u64 = 300;

pub(super) fn each_case(check: impl Fn(&mut Rng)) {
    let cases = match std::env::var("RANDOM_CASES") {
        Ok(number) => number.parse().expect("RANDOM_CASES is a number"),
        Err(_) => CASES,
    };
    for case in 0..cases {
        check(&mut Rng::with_seed(SEED ^ case));
    }
}

/// Pieces that mean something in Markdown, in our placeholders or to a
/// terminal, between ordinary words.
const PIECES: [&str; 53] = [
    "word",
    "a",
    "Zürich",
    "1",
    " ",
    " ",
    " ",
    "  ",
    "\n",
    "\n\n",
    "\t",
    "*",
    "**",
    "_",
    "__",
    "~~",
    "~",
    "`",
    "```",
    "[",
    "]",
    "(",
    ")",
    "](https://example.com)",
    "[a]: b",
    "<",
    ">",
    "<b>",
    "<!--",
    "&amp;",
    "&",
    "\\",
    "#",
    "# ",
    "- ",
    "+ ",
    "1. ",
    "2) ",
    "- [ ] ",
    "[x]",
    "> ",
    "---",
    "===",
    "|",
    "| - |",
    "!",
    "https://example.com/a_b",
    "{{",
    "}}",
    "{{mention 1: @Anna}}",
    "\u{202e}",
    "\u{a0}",
    "\u{1b}",
];

pub(super) fn words(rng: &mut Rng, most: usize) -> String {
    (0..rng.usize(1..=most))
        .map(|_| PIECES[rng.usize(..PIECES.len())])
        .collect()
}

pub(super) fn list(
    rng: &mut Rng,
    depth: usize,
    one: impl Fn(&mut Rng, usize) -> Value,
) -> Vec<Value> {
    (0..rng.usize(1..4)).map(|_| one(rng, depth + 1)).collect()
}

pub(super) fn inline(rng: &mut Rng, _: usize) -> Value {
    match rng.u8(..12) {
        0 => json!({"type":"hardBreak"}),
        1 => json!({"type":"mention","attrs":{"id":"1","text":words(rng, 3)}}),
        2 => json!({"type":"status","attrs":{"text":words(rng, 3),"color":"red"}}),
        3 => json!({"type":"emoji","attrs":{"shortName":":a:"}}),
        4 => json!({"type":"text","text":words(rng, 4),"marks":[{"type":"code"}]}),
        5 => json!({"type":"text","text":words(rng, 4),"marks":[{"type":"underline"}]}),
        6..9 => json!({"type":"text","text":words(rng, 4),"marks":marks(rng)}),
        _ => json!({"type":"text","text":words(rng, 6)}),
    }
}

pub(super) fn marks(rng: &mut Rng) -> Vec<Value> {
    let link = json!({"type":"link","attrs":{"href":"https://example.com/(a_b)"}});
    [
        json!({"type":"strong"}),
        json!({"type":"em"}),
        json!({"type":"strike"}),
        link,
    ]
    .into_iter()
    .filter(|_| rng.bool())
    .collect()
}

pub(super) fn block(rng: &mut Rng, depth: usize) -> Value {
    let kinds = if depth > 4 { 5 } else { 13 };
    match rng.u8(..kinds) {
        0 => json!({"type":"paragraph"}),
        1 => {
            json!({"type":"heading","attrs":{"level":rng.u8(1..7)},"content":list(rng, depth, inline)})
        }
        2 => json!({"type":"codeBlock","content":[{"type":"text","text":words(rng, 6)}]}),
        3 | 4 => json!({"type":"paragraph","attrs":{"localId":words(rng, 1)},
            "content":list(rng, depth, inline)}),
        5 => json!({"type":"rule"}),
        6 => json!({"type":"blockquote","content":list(rng, depth, block)}),
        7 => json!({"type":"bulletList","content":list(rng, depth, item)}),
        8 => json!({"type":"orderedList","attrs":{"order":rng.u32(..)},
            "content":list(rng, depth, item)}),
        9 => json!({"type":"taskList","attrs":{"localId":""},"content":list(rng, depth, task)}),
        10 => {
            json!({"type":"panel","attrs":{"panelType":"info"},"content":list(rng, depth, block)})
        }
        11 => table(rng, depth),
        _ => json!({"type":words(rng, 2),"content":words(rng, 2)}),
    }
}

pub(super) fn item(rng: &mut Rng, depth: usize) -> Value {
    json!({"type":"listItem","content":list(rng, depth, block)})
}

pub(super) fn task(rng: &mut Rng, depth: usize) -> Value {
    json!({"type":"taskItem","attrs":{"localId":words(rng, 1),"state":"TODO"},
        "content":list(rng, depth, inline)})
}

pub(super) fn table(rng: &mut Rng, depth: usize) -> Value {
    let columns = rng.usize(1..4);
    let rows: Vec<_> = (0..rng.usize(1..4))
        .map(|row| {
            let kind = if row == 0 { "tableHeader" } else { "tableCell" };
            let cells: Vec<_> = (0..columns)
                .map(|_| {
                    json!({"type":kind,"content":[
                    {"type":"paragraph","content":list(rng, depth, inline)}]})
                })
                .collect();
            json!({"type":"tableRow","content":cells})
        })
        .collect();
    json!({"type":"table","content":rows})
}

pub(super) fn document(rng: &mut Rng) -> Value {
    json!({"type":"doc","version":1,"content":list(rng, 0, block)})
}
