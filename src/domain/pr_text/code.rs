//! Puts foreign text into code, where GitHub does nothing with it.

use crate::clean::show_hidden;
use crate::domain::closes_nothing;

/// How many characters of a name or a reason are shown.
const MAX_SHOWN: usize = 300;

/// One line, in which everything that nobody sees has a name, and which closes no issue.
pub(super) fn line(text: &str) -> String {
    let mut line = String::new();
    for c in show_hidden(text).chars() {
        match c {
            '\t' => line.push_str("    "),
            '\n' => line.push_str("<U+000A>"),
            '\r' => line.push_str("<U+000D>"),
            _ => line.push(c),
        }
    }
    closes_nothing(&line)
}

/// The text within a sentence. If it is long, it ends with `…`.
pub(super) fn span(text: &str) -> String {
    let text = text.trim();
    // More of a long word isn't even looked at.
    let end = text.char_indices().nth(MAX_SHOWN + 1);
    let line = line(end.map_or(text, |(end, _)| &text[..end]));
    let text = match line.char_indices().nth(MAX_SHOWN) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    };
    let ticks = "`".repeat(longest_run(&text) + 1);
    // GitHub takes one space off each side again.
    let is_apart = text.is_empty() || text.starts_with('`') || text.ends_with('`');
    let space = if is_apart { " " } else { "" };
    format!("{ticks}{space}{text}{space}{ticks}")
}

/// Whether all of a reason can be read in the pull request.
pub fn fits_as_reason(text: &str) -> bool {
    line(text.trim()).chars().count() <= MAX_SHOWN
}

/// These lines as the block of a difference.
pub(super) fn block(lines: &[String]) -> String {
    fenced("diff", lines)
}

/// These lines as a block of code in this language.
pub(super) fn fenced(language: &str, lines: &[String]) -> String {
    let text = lines.join("\n");
    let fence = "`".repeat(3.max(longest_run(&text) + 1));
    format!("{fence}{language}\n{text}\n{fence}\n")
}

fn longest_run(text: &str) -> usize {
    let runs = text.split(|c| c != '`').map(str::len);
    runs.max().unwrap_or_default()
}
