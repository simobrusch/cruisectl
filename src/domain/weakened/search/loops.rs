//! Loops that surely run at least once, because the list they go through is written in
//! their head: `for x in [1, 2] { ... }`.

use super::super::scan::{Scan, Tongue};
use super::runs::{Range, on_level};

/// The code of such a loop, if these tokens are one.
pub(super) fn code_of_loop(scan: &Scan, (from, to): Range) -> Option<Range> {
    if scan.code(from) != "for" {
        return None;
    }
    match scan.tongue() {
        Tongue::Rust => {
            let mut list = behind(scan, (from, to), "in")?;
            list += usize::from(scan.code(list) == "&");
            if scan.code(list) == "vec" && scan.code(list + 1) == "!" {
                list += 2;
            }
            is_filled(scan, list, "[").then(|| block(scan, scan.skip(list), to))?
        }
        Tongue::Script => {
            let (first, end) = scan.inside(from + 1);
            let list = behind(scan, (first, end), "of")?;
            let is_whole = scan.skip(list) == end && is_filled(scan, list, "[");
            is_whole.then(|| block(scan, end + 1, to))?
        }
        Tongue::Python => {
            let list = behind(scan, (from, to), "in")?;
            // `(cards)` is none.
            let is_list = is_filled(scan, list, "[")
                || is_filled(scan, list, "(")
                    && on_level(scan, scan.inside(list)).any(|i| scan.code(i) == ",");
            let colon = scan.skip(list);
            let is_else = |i: usize| scan.code(i) == "else" && scan.is_first(i);
            let has_else = on_level(scan, (colon, to)).any(is_else);
            (is_list && scan.code(colon) == ":" && !has_else).then_some((colon + 1, to))
        }
        Tongue::Go => {
            // `[]int{1, 2}` and `[...]int{1, 2}`
            let kind = behind(scan, (from, to), "range")?;
            let size = scan.inside(kind);
            let is_list = scan.code(kind) == "[" && (size.0..size.1).all(|i| scan.code(i) == ".");
            let open = last_block(scan, (from, to))?;
            let list = scan.partner(open.checked_sub(1)?)?;
            let is_type = |i: usize| scan.is_word(i) || ".*[{".contains(scan.code(i));
            let is_plain = on_level(scan, (scan.skip(kind), list)).all(is_type);
            (is_list && is_plain && is_filled(scan, list, "{")).then(|| block(scan, open, to))?
        }
        Tongue::Java => {
            // `new int[] {1, 2}`
            let (first, end) = scan.inside(from + 1);
            let start = behind(scan, (first, end), ":")?;
            let list = scan.partner(end.checked_sub(1)?)?;
            let is_list = scan.code(start) == "new"
                && scan.is_word(start + 1)
                && (scan.code(start + 2), scan.code(start + 3)) == ("[", "]")
                && list == start + 4;
            (is_list && is_filled(scan, list, "{")).then(|| block(scan, end + 1, to))?
        }
    }
}

/// The token behind the first one of these words.
fn behind(scan: &Scan, code: Range, word: &str) -> Option<usize> {
    let mut all = on_level(scan, code);
    all.find(|&i| scan.code(i) == word).map(|i| i + 1)
}

/// The inside of the braces that start here, if nothing follows them.
fn block(scan: &Scan, open: usize, to: usize) -> Option<Range> {
    (scan.code(open) == "{" && scan.skip(open) == to).then(|| scan.inside(open))
}

fn last_block(scan: &Scan, code: Range) -> Option<usize> {
    on_level(scan, code).filter(|&i| scan.code(i) == "{").last()
}

/// Whether this bracket has something in it that surely is one element. `[1; n]`,
/// `[...cards]` and `[x for x in cards]` can be empty.
fn is_filled(scan: &Scan, open: usize, bracket: &str) -> bool {
    let (from, to) = scan.inside(open);
    let spread = match scan.tongue() {
        Tongue::Script => Some("."),
        Tongue::Python => Some("*"),
        _ => None,
    };
    let is_made = |i: usize| matches!(scan.code(i), ";" | "for");
    let mut parts = scan.parts(from, to).into_iter();
    scan.code(open) == bracket
        && !on_level(scan, (from, to)).any(is_made)
        && parts.any(|(from, _)| Some(scan.code(from)) != spread)
}
