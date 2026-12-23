//! Text that stands for itself, such as the entries of lists and the rows of
//! tables. Criteria are taken from a description with this, and found again in
//! it.

use super::{Span, SpanKind, plain_line, plain_row};

/// One text per entry, row, paragraph or block of code.
#[derive(Default)]
pub struct Entries {
    /// With the depth of an entry of a list.
    texts: Vec<(Option<u8>, String)>,
}

impl Entries {
    pub fn add(&mut self, text: &str) {
        self.texts.push((None, text.trim().into()));
    }

    /// A further paragraph of an entry has no marker and belongs to the last
    /// entry at its depth.
    pub fn add_item(&mut self, depth: u8, marker: &str, spans: &[Span]) {
        let depth = Some(depth);
        let text = valid_line(spans);
        if marker.is_empty() {
            let mut before = self.texts.iter_mut().rev();
            if let Some((_, entry)) = before.find(|(level, _)| *level == depth) {
                return join(entry, text.trim());
            }
        }
        self.texts.push((depth, text.trim().into()));
    }

    pub fn into_texts(self) -> impl Iterator<Item = String> {
        let texts = self.texts.into_iter().map(|(_, text)| text);
        texts.filter(|text| !text.is_empty())
    }
}

/// The text with its marks, or nothing if none of it counts.
pub fn valid_line(spans: &[Span]) -> String {
    if spans.iter().all(is_gone) {
        return String::new();
    }
    plain_line(spans)
}

pub fn valid_row(cells: &[Vec<Span>]) -> String {
    if cells.iter().flatten().all(is_gone) {
        return String::new();
    }
    plain_row(cells)
}

/// Struck out, or only a hint about what to write.
fn is_gone(span: &Span) -> bool {
    span.strike || span.kind == SpanKind::Placeholder || span.text.trim().is_empty()
}

/// Appends in place, because an entry can have very many paragraphs.
fn join(entry: &mut String, more: &str) {
    if !entry.is_empty() && !more.is_empty() {
        entry.push(' ');
    }
    entry.push_str(more);
}
