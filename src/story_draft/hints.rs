//! Hints are HTML comments in Markdown, such as `<!-- Who needs this? -->`.

use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag};

const OPEN: &str = "<!--";
const CLOSE: &str = "-->";
/// Real texts need one or two. The limits keep a text that was made to be slow
/// from being so.
const MOST_PARSES: usize = 50;
const MOST_PASSES: usize = 8;
const OPEN_MESSAGE: &str =
    "Nothing closes the hint that starts here, so what follows is never sent.";
const CODE_MESSAGE: &str = "The <!-- here starts a hint, although it is in code, so all up to the \
                            next --> is never sent.";
const NESTED_MESSAGE: &str = "The hint that starts here has another <!-- in it, so its end may be \
                              missing. All up to the next --> is never sent.";
const JOINED_MESSAGE: &str = "Without the hints from here on, the text around them forms another \
                              hint, which is never sent.";
const LIMIT_MESSAGE: &str = "There are too many hints from here on to tell them from code, so this \
                             can't be sent. Remove some.";

/// Something in a text that the user should know of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextProblem {
    /// Counted from 1.
    pub line: usize,
    pub message: String,
    /// Whether typed text may be left out of the story. Such a draft can't be
    /// sent as it is.
    pub serious: bool,
    /// Whether only a change of the text helps. Otherwise the user may agree to
    /// send it, see [`Draft::confirmed`](super::Draft::confirmed).
    pub must_change: bool,
}

/// A text without hints. In code they are text and stay.
pub(super) struct Plain {
    pub text: String,
    /// Those with hints.
    pub problems: Vec<TextProblem>,
}

/// Removes the hints, and lines that held nothing else. One that nothing closes
/// goes on to the end of the text.
pub(super) fn plain(source: &str) -> Plain {
    let mut text = source.to_string();
    let mut problems = Vec::new();
    // What a later pass finds has no line in the source, so the first hint
    // stands for it.
    let first_line = source.find(OPEN).map_or(1, |at| line_of(source, at));
    // Without one hint, something else can turn into one.
    for pass in 0..MOST_PASSES {
        let hints = match hints(&text) {
            Ok(hints) => hints,
            Err(GaveUp(at)) if pass == 0 => return not_ready(source, line_of(source, at)),
            Err(_) => return not_ready(source, first_line),
        };
        if hints.is_empty() {
            return Plain { text, problems };
        }
        match pass {
            0 => problems = mistakes(source, &hints),
            1 if hints.iter().all(|hint| hint.closed) => {
                problems.push(serious(first_line, JOINED_MESSAGE));
            }
            1 => problems.push(serious(first_line, OPEN_MESSAGE)),
            _ => {}
        }
        text = cut(&text, &hints);
    }
    not_ready(source, first_line)
}

/// The hints that may hold what was not meant as one.
fn mistakes(text: &str, hints: &[Hint]) -> Vec<TextProblem> {
    let (mut line, mut at) = (1, 0);
    let mut problems = Vec::new();
    for hint in hints {
        let start = hint.range.start;
        line += text[at..start].matches('\n').count();
        at = start;
        let message = if !hint.closed {
            OPEN_MESSAGE
        } else if hint.in_code {
            CODE_MESSAGE
        } else if text[start + OPEN.len()..hint.range.end].contains(OPEN) {
            NESTED_MESSAGE
        } else {
            continue;
        };
        problems.push(serious(line, message));
    }
    problems
}

fn not_ready(source: &str, line: usize) -> Plain {
    Plain {
        text: source.to_string(),
        problems: vec![TextProblem {
            must_change: true,
            ..serious(line, LIMIT_MESSAGE)
        }],
    }
}

fn serious(line: usize, message: &str) -> TextProblem {
    TextProblem {
        line,
        message: message.into(),
        serious: true,
        must_change: false,
    }
}

fn line_of(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}

/// How cruisectl reads Markdown here. Without tables, since a small one can
/// make the parser use a lot of memory, and only code and headings matter.
pub(super) fn parser(text: &str) -> Parser<'_> {
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    Parser::new_ext(text, options)
}

struct Hint {
    range: Range<usize>,
    closed: bool,
    /// Whether it starts in inline code.
    in_code: bool,
}

/// Where the limit of [`MOST_PARSES`] was reached.
struct GaveUp(usize);

fn hints(text: &str) -> Result<Vec<Hint>, GaveUp> {
    let mut hints = Vec::new();
    let mut layout = Layout::of(text, 0);
    let mut parses = 1;
    let mut at = 0;
    while let Some(found) = text[at..].find(OPEN) {
        let start = at + found;
        if let Some(block) = around(&layout.blocks, start) {
            at = block.end;
            continue;
        }
        let close = end_of(&text[start + OPEN.len()..]);
        let end = close.map_or(text.len(), |length| start + OPEN.len() + length);
        let closed = close.is_some();
        if closed && layout.keeps(text, start..end) {
            at = end;
            continue;
        }
        let in_code = around(&layout.inline, start).is_some();
        let same = around(&layout.comments, start).is_some_and(|comment| end <= comment.end);
        if !same && text[end..].contains(OPEN) {
            // Markdown ends some hints earlier, at an empty line, so it is wrong
            // about what follows.
            if parses == MOST_PARSES {
                return Err(GaveUp(start));
            }
            parses += 1;
            layout = Layout::of(text, end);
        }
        hints.push(Hint {
            range: start..end,
            closed,
            in_code,
        });
        at = end;
    }
    Ok(hints)
}

/// The length up to the end of the hint whose start is in front of `rest`.
/// `<!-->` and `<!--->` are whole ones.
fn end_of(rest: &str) -> Option<usize> {
    let short = [">", "->"].iter().find(|end| rest.starts_with(**end));
    match short {
        Some(end) => Some(end.len()),
        None => rest.find(CLOSE).map(|at| at + CLOSE.len()),
    }
}

/// Where the Markdown parser sees code and comments, in the order of the text.
struct Layout {
    blocks: Vec<Range<usize>>,
    inline: Vec<Range<usize>>,
    comments: Vec<Range<usize>>,
    tables: Vec<Range<usize>>,
}

impl Layout {
    /// For what follows after `from`.
    fn of(text: &str, from: usize) -> Self {
        let mut layout = Self {
            blocks: Vec::new(),
            inline: Vec::new(),
            comments: Vec::new(),
            tables: tables(text, from),
        };
        for (event, range) in parser(&text[from..]).into_offset_iter() {
            let range = range.start + from..range.end + from;
            match event {
                Event::Start(Tag::CodeBlock(_)) => layout.blocks.push(range),
                Event::Code(_) => layout.inline.push(range),
                Event::Start(Tag::HtmlBlock) | Event::InlineHtml(_) => layout.comments.push(range),
                _ => {}
            }
        }
        layout
    }

    /// Whether a hint is text, since all of it stands in inline code. In a table
    /// a `|` ends the code.
    fn keeps(&self, text: &str, hint: Range<usize>) -> bool {
        around(&self.inline, hint.start).is_some_and(|code| {
            let has_bar = || text[code.clone()].replace("\\|", "").contains('|');
            hint.end <= code.end && !(around(&self.tables, hint.start).is_some() && has_bar())
        })
    }
}

/// The paragraphs that may be tables, as one of their lines is like `|---|---|`.
fn tables(text: &str, from: usize) -> Vec<Range<usize>> {
    let mut tables = Vec::new();
    let (mut start, mut is_table, mut at) = (from, false, from);
    for line in text[from..].split_inclusive('\n') {
        if line.trim().is_empty() {
            tables.extend(is_table.then_some(start..at));
            (start, is_table) = (at, false);
        }
        let is_mark = |c: char| matches!(c, '|' | ':' | '-' | '>') || c.is_whitespace();
        is_table |= line.contains('-') && line.contains(['|', ':']) && line.chars().all(is_mark);
        at += line.len();
    }
    tables.extend(is_table.then_some(start..at));
    tables
}

fn around(ranges: &[Range<usize>], at: usize) -> Option<&Range<usize>> {
    let next = ranges.partition_point(|range| range.end <= at);
    ranges.get(next).filter(|range| range.contains(&at))
}

fn cut(text: &str, hints: &[Hint]) -> String {
    let is_blank = |part: &str| part.chars().all(|c| c == ' ' || c == '\t');
    let one_gap = |a: &Hint, b: &Hint| is_blank(&text[a.range.end..b.range.start]);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    // Whether a removed line stood right below another one.
    let mut below_text = false;
    let add = |out: &mut String, part: &str, below_text: &mut bool| {
        let line = part.split('\n').next().unwrap_or_default();
        if *below_text && !is_blank(line) {
            // The hint ended the paragraph, so an empty line has to do that now.
            out.push('\n');
        }
        *below_text &= is_blank(part) && !part.contains('\n');
        out.push_str(part);
    };
    for group in hints.chunk_by(one_gap) {
        let (start, end) = (group[0].range.start, group[group.len() - 1].range.end);
        add(&mut out, &text[at..start], &mut below_text);
        at = end;
        let line_end = text[end..].find('\n').map_or(text.len(), |n| end + n);
        if !is_blank(&text[end..line_end]) {
            continue;
        }
        out.truncate(out.trim_end_matches([' ', '\t']).len());
        at = line_end;
        if out.is_empty() || out.ends_with('\n') {
            at = text.len().min(line_end + 1);
            let above = out
                .strip_suffix('\n')
                .and_then(|out| out.rsplit('\n').next());
            below_text |= above.is_some_and(|line| !is_blank(line));
        }
    }
    add(&mut out, &text[at..], &mut below_text);
    out
}

#[cfg(test)]
#[path = "hints_tests.rs"]
mod tests;
