//! Finds the acceptance criteria in a description.

use std::ops::Range;

use crate::domain::{Block, Span};

const TITLES: [&str; 2] = ["acceptance criteria", "akzeptanzkriterien"];

/// The entries of every list in the section that a heading, bold line or
/// expand with the name of the acceptance criteria starts, nested ones
/// included.
///
/// After a heading the section ends at the next heading of the same or a higher
/// level. After a bold line or the title of an expand it ends at any heading or
/// bold line. A panel, quote or expand around the title that holds entries is
/// the limit of the section.
pub fn criteria(blocks: &[Block]) -> Vec<String> {
    let mut page = Page::default();
    page.unpack(blocks);
    let Some(at) = page.lines.iter().position(|line| is_wanted(line)) else {
        return Vec::new();
    };
    let start = page.lines[at];
    let section = |end: usize, whole: bool| {
        let lines = page.lines[at + 1..end].iter().copied();
        entries(lines.take_while(|line| whole || !ends(start, line)))
    };
    // Inner frames come first.
    let around = page.frames.iter().filter(|frame| frame.contains(&at));
    for (nth, frame) in around.enumerate() {
        // All that an expand with the name holds belongs to it. It is the
        // innermost frame around itself; one that merely starts with it isn't.
        let named = nth == 0 && matches!(start, Block::Expand { .. });
        let found = section(frame.end, named);
        if !found.is_empty() {
            return found;
        }
    }
    section(page.lines.len(), false)
}

fn ends(start: &Block, line: &Block) -> bool {
    match (start, line) {
        (Block::Heading(title, _), Block::Heading(level, _)) => level <= title,
        (Block::Heading(..), _) => false,
        _ => title_of(line).is_some(),
    }
}

/// The blocks in reading order, without the frames around them.
#[derive(Default)]
struct Page<'a> {
    lines: Vec<&'a Block>,
    /// The lines of each panel, quote and expand. An expand begins with itself,
    /// which stands for its title.
    frames: Vec<Range<usize>>,
}

impl<'a> Page<'a> {
    fn unpack(&mut self, blocks: &'a [Block]) {
        for block in blocks {
            let start = self.lines.len();
            match block {
                Block::Quote(inner) | Block::Panel { blocks: inner, .. } => self.unpack(inner),
                Block::Expand { blocks: inner, .. } => {
                    self.lines.push(block);
                    self.unpack(inner);
                }
                other => {
                    self.lines.push(other);
                    continue;
                }
            }
            self.frames.push(start..self.lines.len());
        }
    }
}

/// The text of a heading, or of a line that is bold as a whole.
fn title_of(block: &Block) -> Option<String> {
    let blank = |span: &Span| span.text.trim().is_empty();
    match block {
        Block::Heading(_, spans) => Some(plain(spans)),
        Block::Paragraph(spans)
            if spans.iter().any(|span| span.bold && !blank(span))
                && spans.iter().all(|span| span.bold || blank(span)) =>
        {
            Some(plain(spans))
        }
        _ => None,
    }
}

fn is_wanted(block: &Block) -> bool {
    let title = match block {
        Block::Expand { title, .. } => Some(title.clone()),
        other => title_of(other),
    };
    title.is_some_and(|title| {
        let title = title.trim().trim_end_matches(':').trim_end().to_lowercase();
        TITLES.contains(&title.as_str())
    })
}

fn plain(spans: &[Span]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

/// One text per entry. A further paragraph has no marker and belongs to the
/// last entry at its depth.
fn entries<'a>(lines: impl Iterator<Item = &'a Block>) -> Vec<String> {
    let mut entries: Vec<(u8, String)> = Vec::new();
    for block in lines {
        let Block::Item {
            depth,
            marker,
            spans,
        } = block
        else {
            continue;
        };
        let text = plain(spans);
        let text = text.trim();
        let own = entries.iter_mut().rev().find(|(level, _)| level == depth);
        match own.filter(|_| marker.is_empty()) {
            Some((_, entry)) => join(entry, text),
            None => entries.push((*depth, text.to_string())),
        }
    }
    let texts = entries.into_iter().map(|(_, text)| text);
    texts.filter(|text| !text.is_empty()).collect()
}

/// Appends in place, because an entry can have very many paragraphs.
fn join(entry: &mut String, more: &str) {
    if !entry.is_empty() && !more.is_empty() {
        entry.push(' ');
    }
    entry.push_str(more);
}
