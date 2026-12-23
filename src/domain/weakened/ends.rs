//! Where strings, patterns and comments end.

use super::scan::start_of;

/// The longest character of Rust is `'\\u{10_ff_ff}'`, give or take some `_`.
const MAX_CHAR: usize = 24;

/// The end of a string whose quote is at the start of `text`.
pub(super) fn quoted_end(text: &str, quote: &str, over_lines: bool) -> Option<usize> {
    let (bytes, quote) = (text.as_bytes(), quote.as_bytes());
    let mut at = quote.len();
    loop {
        match bytes.get(at)? {
            b'\\' if bytes[at + 1..].starts_with(b"\r\n") => at += 3,
            b'\\' => at += 2,
            b'\n' | b'\r' if !over_lines => return None,
            _ if bytes[at..].starts_with(quote) => return Some(at + quote.len()),
            _ => at += 1,
        }
    }
}

pub(super) fn pattern_end(text: &str) -> Option<usize> {
    let mut in_class = false;
    let mut at = 1;
    loop {
        match text.as_bytes().get(at)? {
            b'\\' => at += 1,
            b'\n' | b'\r' => return None,
            b'[' => in_class = true,
            b']' => in_class = false,
            b'/' if !in_class => return Some(at + 1),
            _ => {}
        }
        at += 1;
    }
}

/// The number of `#` of a raw string that starts here.
pub(super) fn raw_start(text: &str) -> Option<usize> {
    let after = ["r", "br", "cr"]
        .iter()
        .find_map(|start| text.strip_prefix(start))?;
    let hashes = after.bytes().take_while(|byte| *byte == b'#').count();
    after[hashes..].starts_with('"').then_some(hashes)
}

pub(super) fn raw_end(text: &str, hashes: usize) -> Option<usize> {
    let start = text.find('"')? + 1;
    let end = format!("\"{}", "#".repeat(hashes));
    text[start..].find(&end).map(|at| start + at + end.len())
}

/// A character of Rust, but not a lifetime.
pub(super) fn rust_char(text: &str) -> Option<usize> {
    let c = text[1..].chars().next()?;
    if c == '\\' {
        return quoted_end(start_of(text, MAX_CHAR), "'", false);
    }
    let end = 1 + c.len_utf8();
    text[end..].starts_with('\'').then_some(end + 1)
}

/// The end of a comment of Rust, which can have others in it.
pub(super) fn nested_end(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let (mut depth, mut at) = (0_usize, 0);
    while at < bytes.len() {
        let pair = bytes.get(at..at + 2)?;
        match pair {
            b"/*" => depth += 1,
            b"*/" => depth -= 1,
            _ => {
                at += 1;
                continue;
            }
        }
        at += 2;
        if depth == 0 {
            return Some(at);
        }
    }
    None
}
