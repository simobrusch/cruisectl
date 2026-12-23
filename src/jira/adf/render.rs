//! Writes the tree as the Markdown that the user edits.

use super::markdown::parse;
use super::placeholder::Shelf;
use super::spell::{Care, Speller, WAYS, longest_run};
use super::tree::{Block, Inline, Item};

/// The Markdown of each block. Lists that follow each other get different
/// markers, because Markdown would make one of them.
pub(super) fn render(blocks: &[Block], shelf: &Shelf) -> Vec<String> {
    let mut texts = Vec::new();
    let mut last: Option<(bool, bool)> = None;
    for block in blocks {
        let marker = match block {
            Block::List { start, .. } => {
                let ordered = start.is_some();
                let other = last == Some((ordered, false));
                last = Some((ordered, other));
                other
            }
            // Blank lines don't keep lists apart.
            Block::Paragraph(words) if words.is_empty() => false,
            _ => {
                last = None;
                false
            }
        };
        texts.push(render_one(block, marker, shelf));
    }
    texts
}

/// Whether the parser gives back exactly this block for the text.
pub(super) fn is_read_as(text: &str, block: &Block, shelf: &Shelf) -> bool {
    let page = parse(text, Some(shelf));
    let same = matches!(page.tops.as_slice(), [(range, read)] if read == block && range.start == 0);
    same && page.text == text && page.unknown.is_empty() && page.wide_rows.is_empty()
}

fn render_one(block: &Block, other_marker: bool, shelf: &Shelf) -> String {
    match block {
        Block::Paragraph(words) => careful(block, shelf, |care| line(words, shelf, care)),
        Block::Heading(level, words) => careful(block, shelf, |care| {
            let signs = "#".repeat(usize::from(*level));
            trimmed(&format!("{signs} {}", line(words, shelf, care))).into()
        }),
        Block::Code { language, text } => {
            let fence = "`".repeat(longest_run(text, '`').max(2) + 1);
            let end = if text.is_empty() { "" } else { "\n" };
            format!("{fence}{language}\n{text}{end}{fence}")
        }
        Block::Quote(blocks) => prefixed(&render(blocks, shelf).join("\n\n")),
        Block::List { start, items } => list(*start, items, other_marker, shelf),
        Block::Table(rows) => careful(block, shelf, |care| table(rows, shelf, care)),
        Block::Rule => "---".into(),
    }
}

/// The first way of writing it that is read as what it is.
fn careful(block: &Block, shelf: &Shelf, write: impl Fn(Care) -> String) -> String {
    let ways = WAYS.map(&write);
    let right = ways.iter().find(|text| is_read_as(text, block, shelf));
    right.unwrap_or(&ways[0]).clone()
}

fn line(words: &[Inline], shelf: &Shelf, care: Care) -> String {
    let in_cell = false;
    Speller {
        shelf,
        care,
        in_cell,
    }
    .line(words)
}

fn prefixed(text: &str) -> String {
    let quoted = text.split('\n').map(|line| match line {
        "" => ">".to_string(),
        line => format!("> {line}"),
    });
    quoted.collect::<Vec<_>>().join("\n")
}

fn list(start: Option<u64>, items: &[Item], other_marker: bool, shelf: &Shelf) -> String {
    let mut number = start.unwrap_or(0);
    let mut texts = Vec::new();
    for entry in items {
        let marker = match (start, other_marker) {
            (None, false) => "-".to_string(),
            (None, true) => "*".to_string(),
            (Some(_), false) => format!("{number}."),
            (Some(_), true) => format!("{number})"),
        };
        number = number.saturating_add(1);
        texts.push(item(&marker, entry, shelf));
    }
    texts.join("\n")
}

fn item(marker: &str, item: &Item, shelf: &Shelf) -> String {
    let mut text = match item.task {
        Some(true) => "[x] ".to_string(),
        Some(false) => "[ ] ".to_string(),
        None => String::new(),
    };
    if item.task.is_some() && item.words().is_empty() && !item.blocks.is_empty() {
        text = format!("{}\n", trimmed(&text));
    }
    for (at, part) in render(&item.blocks, shelf).iter().enumerate() {
        if at > 0 {
            let near = matches!(&item.blocks[at - 1], Block::Paragraph(_));
            let tight = near && follows_directly(&item.blocks[at]);
            text.push_str(if tight { "\n" } else { "\n\n" });
        }
        text.push_str(part);
    }
    let indent = " ".repeat(marker.len() + 1);
    let indented = text.replace('\n', &format!("\n{indent}"));
    let full = format!("{marker} {indented}");
    // Blank lines have no indentation.
    let lines = full
        .split('\n')
        .map(|line| if line == indent { "" } else { line });
    trimmed(&lines.collect::<Vec<_>>().join("\n")).into()
}

/// Without the end that has no meaning in Markdown. Other spaces, such as one
/// that doesn't break, belong to the text.
pub(super) fn trimmed(text: &str) -> &str {
    text.trim_end_matches([' ', '\t', '\n'])
}

/// Whether a list may follow a paragraph without a blank line. Markdown allows
/// it only if it starts with 1 and with some text.
fn follows_directly(block: &Block) -> bool {
    let Block::List { start, items } = block else {
        return false;
    };
    let full = |item: &Item| item.task.is_some() || !item.blocks.is_empty();
    start.is_none_or(|start| start == 1) && items.first().is_some_and(full)
}

fn table(rows: &[Vec<Vec<Inline>>], shelf: &Shelf, care: Care) -> String {
    let in_cell = true;
    let speller = Speller {
        shelf,
        care,
        in_cell,
    };
    let mut lines: Vec<String> = Vec::new();
    for row in rows {
        let cells: Vec<_> = row.iter().map(|cell| speller.line(cell)).collect();
        lines.push(format!("| {} |", cells.join(" | ")));
        if lines.len() == 1 {
            lines.push(format!("|{}", " --- |".repeat(row.len())));
        }
    }
    lines.join("\n")
}
