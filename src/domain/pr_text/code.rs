//! Puts foreign text into code, where GitHub does nothing with it.

use crate::clean::show_hidden;

/// How many characters of a name or a reason are shown.
const MAX_SHOWN: usize = 300;

/// GitHub closes the issue that comes after one of them in the message of a commit.
const CLOSING: &str = "close closes closed fix fixes fixed resolve resolves resolved";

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
    without_closing(&line)
}

/// With a space in each number that comes after a closing word.
fn without_closing(line: &str) -> String {
    let mut is_after = false;
    let mut safe = String::new();
    for word in line.split_inclusive(char::is_whitespace) {
        let start = word.trim_start_matches(|c: char| !c.is_alphanumeric());
        let (start, rest) = start.split_once(':').unwrap_or((start, ""));
        let start = start.trim_end().to_ascii_lowercase();
        let is_closing = CLOSING.split(' ').any(|word| word == start);
        // A colon can stand by itself.
        let is_nothing = word.trim_end().trim_matches(':').is_empty();
        let has_number = is_after || is_closing && !rest.is_empty();
        let number = has_number.then(|| number_in(word)).flatten();
        let (before, number) = word.split_at(number.unwrap_or(word.len()));
        safe.push_str(before);
        if !number.is_empty() {
            safe.push(' ');
            safe.push_str(number);
        }
        is_after = is_closing || is_after && is_nothing;
    }
    safe
}

/// Where the number of an issue starts, as in `#12`, `GH-12` and an address.
fn number_in(word: &str) -> Option<usize> {
    let mut before = ' ';
    word.char_indices().find_map(|(at, c)| {
        let is_start = c.is_ascii_digit() && "#-/".contains(before);
        before = c;
        is_start.then_some(at)
    })
}

/// The text within a sentence. If it is long, it ends with `…`.
pub(super) fn span(text: &str) -> String {
    let line = line(text.trim());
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

/// These lines as the block of a difference.
pub(super) fn block(lines: &[String]) -> String {
    let text = lines.join("\n");
    let fence = "`".repeat(3.max(longest_run(&text) + 1));
    format!("{fence}diff\n{text}\n{fence}\n")
}

fn longest_run(text: &str) -> usize {
    let runs = text.split(|c| c != '`').map(str::len);
    runs.max().unwrap_or_default()
}
