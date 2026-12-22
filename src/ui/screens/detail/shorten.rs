//! Making rows fit without losing what matters in them.

use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;

use super::doc::Cut;
use crate::ui::text::{clean, fit, width};

const MARK: &str = "…";
/// Names of people, agents and workflows are cut here where others follow.
const NAME: usize = 24;
/// The least that is left of a long text.
pub const LEAST: usize = 8;

/// The text of a row that gives way to the others.
pub struct Long {
    span: Span<'static>,
    loses_start: bool,
    most: usize,
}

impl Long {
    /// A text that loses its end.
    pub fn text(span: Span<'static>) -> Self {
        Self {
            span,
            loses_start: false,
            most: usize::MAX,
        }
    }

    /// A path. It loses its start, because its end says the most.
    pub fn path(span: Span<'static>) -> Self {
        Self {
            loses_start: true,
            ..Self::text(span)
        }
    }

    pub fn at_most(self, most: usize) -> Self {
        Self { most, ..self }
    }
}

/// A name from outside that leaves room for what is said about it.
pub fn name(text: &str) -> String {
    fit(&clean(text), NAME)
}

/// The end of a path in at most `limit` columns, whole folders if possible.
pub fn fit_path(path: &str, limit: usize) -> String {
    if width(path) <= limit {
        return path.into();
    }
    let Some(room) = limit.checked_sub(width(MARK)) else {
        return String::new();
    };
    let mut used = 0;
    let too_far = path.grapheme_indices(true).rev().find(|(_, grapheme)| {
        used += width(grapheme);
        used > room
    });
    let end = too_far.map_or(path, |(at, grapheme)| &path[at + grapheme.len()..]);
    let folder = end.find('/').map_or(end, |at| &end[at..]);
    format!("{MARK}{folder}")
}

/// The row in at most `limit` columns, with the long text cut first.
pub fn fit_with(
    before: Vec<Span<'static>>,
    long: Long,
    after: Vec<Span<'static>>,
    limit: usize,
) -> (Line<'static>, Option<Cut>) {
    let Long {
        span,
        loses_start,
        most,
    } = long;
    let fixed = before.iter().chain(&after);
    let fixed: usize = fixed.map(|span| width(&span.content)).sum();
    let room = limit.saturating_sub(fixed).max(LEAST).min(most);
    let whole = &span.content;
    let shown = if loses_start {
        fit_path(whole, room)
    } else {
        fit(whole, room)
    };
    let cut = (shown != **whole).then(|| {
        let kept = shown.len().saturating_sub(MARK.len());
        let start = content(&before).len();
        let hidden = if loses_start {
            start..start + whole.len() - kept
        } else {
            start + kept..start + whole.len()
        };
        let text = content(&before) + whole + &content(&after);
        Cut { text, hidden }
    });
    let shown = Span::styled(shown, span.style);
    let spans = before.into_iter().chain([shown]).chain(after).collect();
    let (line, cut_again) = fit_line(spans, limit);
    (line, cut_again.or(cut))
}

/// The spans in at most `limit` columns, ending with `…` if they were cut.
pub fn fit_line(spans: Vec<Span<'static>>, limit: usize) -> (Line<'static>, Option<Cut>) {
    let total: usize = spans.iter().map(|span| width(&span.content)).sum();
    if total <= limit {
        return (Line::from(spans), None);
    }
    let text = content(&spans);
    let mut room = limit;
    let mut shown = Vec::new();
    for span in spans {
        let columns = width(&span.content);
        if columns < room {
            room -= columns;
            shown.push(span);
            continue;
        }
        // More follows, so even a span that just fits has to end with a mark.
        let text = fit(&format!("{} ", span.content), room);
        shown.push(Span::styled(text, span.style));
        break;
    }
    let kept = content(&shown).len().saturating_sub(MARK.len());
    let hidden = kept..text.len();
    (Line::from(shown), Some(Cut { text, hidden }))
}

fn content(spans: &[Span]) -> String {
    spans.iter().map(|span| span.content.as_ref()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_spans_is_cut_as_a_whole() {
        let cut = |limit| {
            let spans = ["abc", "def"].map(Span::raw).to_vec();
            fit_line(spans, limit).0.to_string()
        };

        for (limit, text) in [(6, "abcdef"), (5, "abcd…"), (3, "ab…"), (1, "…"), (0, "")] {
            assert_eq!(cut(limit), text, "{limit}");
        }
    }

    #[test]
    fn a_path_keeps_its_end() {
        for (limit, text) in [
            (16, "src/web/retry.rs"),
            (14, "…/web/retry.rs"),
            (13, "…/retry.rs"),
            (8, "…etry.rs"),
            (1, "…"),
            (0, ""),
        ] {
            assert_eq!(fit_path("src/web/retry.rs", limit), text, "{limit}");
        }
        assert_eq!(fit_path("日本/日本.rs", 9), "…/日本.rs");
    }

    #[test]
    fn a_long_text_gives_way_to_its_neighbors() {
        let row = |long: Long, limit| {
            let line = fit_with(vec![Span::raw("a ")], long, vec![Span::raw(" z")], limit);
            line.0.to_string()
        };
        let text = || Span::raw("one/two/three");

        assert_eq!(row(Long::text(text()), 17), "a one/two/three z");
        assert_eq!(row(Long::text(text()), 14), "a one/two/t… z");
        assert_eq!(row(Long::path(text()), 16), "a …/two/three z");
        assert_eq!(row(Long::path(text()).at_most(8), 40), "a …/three z");
        // Without room for anything else the end goes after all.
        assert_eq!(row(Long::text(text()), 10), "a one/two…");
    }
}
