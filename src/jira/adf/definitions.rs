//! Definitions of links, such as `[a]: https://example.com`. Markdown takes
//! them out of the text, and with them whatever only looks like one. Here
//! nothing the user writes may vanish, so they stay ordinary text.

use std::ops::Range;

use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use super::plain_table::options;

/// One pass finds all definitions. A second one is for those that only the
/// first brought to light.
const PASSES: usize = 4;

/// The same Markdown with a backslash in front of each definition.
pub(super) fn without_definitions(markdown: &str) -> String {
    let mut text = markdown.to_string();
    for _ in 0..PASSES {
        let parser = Parser::new_ext(&text, options(&text));
        if parser.reference_definitions().iter().next().is_none() {
            break;
        }
        let shown = shown_ranges(parser);
        text = escaped(&text, &shown);
    }
    text
}

/// What the parser shows, in order. Definitions are what it leaves out.
fn shown_ranges(parser: Parser<'_>) -> Vec<Range<usize>> {
    let events = parser.into_offset_iter();
    let leaves = events.filter(|(event, _)| {
        !matches!(
            event,
            Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::Item)
                | Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item)
        )
    });
    leaves.map(|(_, range)| range).collect()
}

fn escaped(text: &str, shown: &[Range<usize>]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut done = 0;
    let mut shown = shown.iter().peekable();
    let mut covered = 0;
    for (at, _) in text.match_indices('[') {
        while let Some(range) = shown.next_if(|range| range.start <= at) {
            covered = covered.max(range.end);
        }
        if at >= covered && is_label(&text[at..]) && !text[..at].ends_with('\\') {
            out.push_str(&text[done..at]);
            out.push('\\');
            done = at;
        }
    }
    out.push_str(&text[done..]);
    out
}

/// Whether `[...]:` starts here.
pub(super) fn is_label(text: &str) -> bool {
    let mut escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '[' => return false,
            ']' => return text[at + 1..].starts_with(':'),
            _ => {}
        }
    }
    false
}
