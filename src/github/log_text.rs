//! Reads the log of a job or a step.

use std::borrow::Cow;

use jiff::Timestamp;

use crate::clean::clean;
use crate::domain::{LineKind, LogLine, Row};

#[cfg(test)]
mod tests;

const MAX_LINES: usize = 100_000;
/// Of a line that is shown.
const MAX_CHARS: usize = 4_000;
/// Of a line that is looked at. Most of it can be escape codes.
const MAX_BYTES: usize = 64 * 1024;
/// The longest time that is still read.
const MAX_TIME: usize = 40;
/// Of a text that keeps its lines.
const MAX_TEXT_LINES: usize = 100;
const CUT_MARK: &str = " [cut]";
const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";

/// All lines, or the last [`MAX_LINES`]: a job ends soon after it failed.
pub fn log_lines(raw: &[u8]) -> Vec<LogLine> {
    let raw = raw.strip_prefix(BYTE_ORDER_MARK).unwrap_or(raw);
    if raw.is_empty() {
        return Vec::new();
    }
    let raw = raw.strip_suffix(b"\n").unwrap_or(raw);
    let count = raw.split(|byte| *byte == b'\n').count();
    let left_out = count.saturating_sub(MAX_LINES);
    let note = (left_out > 0).then(|| LogLine {
        at: None,
        kind: LineKind::Cut,
        text: format!("The first {left_out} lines are left out."),
    });
    let lines = raw.split(|byte| *byte == b'\n').skip(left_out);
    note.into_iter().chain(lines.map(line)).collect()
}

fn line(raw: &[u8]) -> LogLine {
    let (at, raw) = time(raw);
    let mut parts = raw.split(|byte| *byte == b'\r');
    let (kind, first) = kind(tidy(&start_of_bytes(parts.next().unwrap_or_default())));
    // A terminal shows only what was written last.
    let last = parts.rfind(|part| !part.trim_ascii().is_empty());
    let text = last.map_or(first, |last| tidy(&start_of_bytes(last)));
    LogLine { at, kind, text }
}

/// One byte more than allowed shows `tidy` that the text is too long.
fn start_of_bytes(raw: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(&raw[..raw.len().min(MAX_BYTES + 1)])
}

/// Splits `2026-12-22T19:51:43.6841990Z text`.
fn time(line: &[u8]) -> (Option<Timestamp>, &[u8]) {
    let head = &line[..line.len().min(MAX_TIME + 1)];
    let end = head.iter().position(u8::is_ascii_whitespace);
    let end = end.unwrap_or(line.len()).min(line.len());
    let time = str::from_utf8(&line[..end]).ok();
    let time =
        time.filter(|time| time.len() <= MAX_TIME && time.contains('T') && time.ends_with('Z'));
    match time.and_then(|time| time.parse().ok()) {
        Some(at) => (
            Some(at),
            line[end..].strip_prefix(b" ").unwrap_or(&line[end..]),
        ),
        None => (None, line),
    }
}

/// Splits `##[error]text`.
fn kind(text: String) -> (LineKind, String) {
    let Some((name, rest)) = text.strip_prefix("##[").and_then(|t| t.split_once(']')) else {
        return (LineKind::Plain, text);
    };
    let kind = match name {
        "group" => LineKind::Group,
        "endgroup" => LineKind::GroupEnd,
        "command" => LineKind::Command,
        "debug" => LineKind::Debug,
        "notice" => LineKind::Notice,
        "warning" => LineKind::Warning,
        "error" => LineKind::Error,
        _ if name.starts_with("start-action") || name.starts_with("end-action") => {
            return (LineKind::Action, name.to_string());
        }
        _ => return (LineKind::Plain, text),
    };
    (kind, rest.to_string())
}

/// One line, safe to show and not too long. Tabs become four spaces, since
/// they are the indentation of some languages.
pub(super) fn tidy(line: &str) -> String {
    let part = start_of(line, MAX_BYTES);
    let text = clean(&without_codes(part).replace('\t', "    "));
    let end = text.char_indices().nth(MAX_CHARS).map(|(at, _)| at);
    match end {
        Some(end) => text[..end].to_string() + CUT_MARK,
        None if part.len() < line.len() => text + CUT_MARK,
        None => text,
    }
}

/// The same for a line of code, which keeps its tabs. It is cut only after
/// [`Row::MOST`] characters, so that the mark can be told from code.
pub(super) fn tidy_code(line: &str) -> String {
    let text = without_codes(line);
    let parts: Vec<String> = text.split('\t').map(clean).collect();
    let mut text = parts.join("\t");
    if let Some((end, _)) = text.char_indices().nth(Row::MOST) {
        text.truncate(end);
        text.push_str(CUT_MARK);
    }
    text
}

/// The same as [`tidy`] for a text of several lines, which stay separate.
pub(super) fn tidy_lines(text: &str) -> String {
    let (text, is_cut) = first_lines(text);
    text + if is_cut { CUT_MARK } else { "" }
}

/// The same without a mark, but it says whether the text goes on.
pub(super) fn first_lines(text: &str) -> (String, bool) {
    let mut lines = text.split('\n');
    let shown: Vec<String> = lines.by_ref().take(MAX_TEXT_LINES).map(tidy).collect();
    (shown.join("\n"), lines.next().is_some())
}

/// At most `bytes` of the text, without splitting a character.
fn start_of(text: &str, bytes: usize) -> &str {
    let end = (0..=bytes.min(text.len())).rev();
    let end = end.into_iter().find(|at| text.is_char_boundary(*at));
    &text[..end.unwrap_or(0)]
}

/// The text without the codes that color it, move the cursor or set a title.
/// A code without an end hides nothing: what follows it stays.
fn without_codes(text: &str) -> String {
    let is_start = |c: char| {
        matches!(
            c,
            '\u{1b}' | '\u{90}' | '\u{98}' | '\u{9b}' | '\u{9d}'..='\u{9f}'
        )
    };
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    // Once an end is missing it stays missing. Looking for it each time would
    // take forever on a line full of such codes.
    let mut has_end = true;
    while let Some(at) = rest.find(is_start) {
        result.push_str(&rest[..at]);
        rest = after_code(&rest[at..], &mut has_end);
    }
    result + rest
}

/// What follows the code at the start of the text.
fn after_code<'a>(code: &'a str, has_end: &mut bool) -> &'a str {
    let mut chars = code.chars();
    let start = match chars.next() {
        Some('\u{1b}') => chars.clone().next().unwrap_or('\u{1b}'),
        // The same codes as one character.
        Some('\u{9b}') => return after_params(chars.as_str()),
        _ => return after_string(chars.as_str(), has_end),
    };
    let after_escape = chars.as_str();
    match start {
        '[' => after_params(&after_escape[1..]),
        ']' | 'P' | 'X' | '^' | '_' => after_string(&after_escape[1..], has_end),
        ' '..='/' => after_final(after_escape.trim_start_matches(|c| matches!(c, ' '..='/'))),
        _ => after_final(after_escape),
    }
}

/// After codes such as `[31m`.
fn after_params(text: &str) -> &str {
    after_final(text.trim_start_matches(|c| matches!(c, ' '..='?')))
}

fn after_final(text: &str) -> &str {
    text.strip_prefix(|c| matches!(c, '0'..='~'))
        .unwrap_or(text)
}

/// After codes that hold a text of their own, such as the title of the window.
fn after_string<'a>(text: &'a str, has_end: &mut bool) -> &'a str {
    if !*has_end {
        return text;
    }
    let mut chars = text.char_indices().peekable();
    let mut end = None;
    // One look at each character: a search per kind of end would go through the
    // whole rest again and again for a kind that is missing.
    while let Some((at, c)) = chars.next() {
        let is_escape = c == '\u{1b}' && chars.peek().is_some_and(|(_, next)| *next == '\\');
        if is_escape || matches!(c, '\u{7}' | '\u{9c}') {
            end = Some(at + c.len_utf8() + usize::from(is_escape));
            break;
        }
    }
    *has_end = end.is_some();
    &text[end.unwrap_or(0)..]
}
