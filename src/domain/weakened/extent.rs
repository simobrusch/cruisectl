//! From where to where a test goes in its file, to show no more and no less of it.

use super::scan::{Scan, Tongue};

/// The bytes of a test. `first` is one of its first tokens, and what stands before it on
/// its line belongs to it, as do its attributes, annotations and decorators. The tokens end
/// before `end`, but brackets that were opened in the test are closed in it too.
///
/// Comments above it don't belong to it. They can be about more than this one.
pub(super) fn extent(scan: &Scan, first: usize, end: usize) -> (usize, usize) {
    let first = with_marks(scan, start_on_line(scan, first));
    let last = last_of(scan, first, end);
    let bytes = |i: usize| scan.tokens.get(i).map(|token| (token.start, token.end));
    match (bytes(first), bytes(last)) {
        (Some((start, _)), Some((_, end))) => (start, end.max(start)),
        _ => (0, 0),
    }
}

/// Goes over words such as `pub async` or `t.`.
fn start_on_line(scan: &Scan, mut first: usize) -> usize {
    let is_other = |i| matches!(scan.code(i), ";" | "," | "{" | "}" | "(" | ")" | "[" | "]");
    while first > 0 && !scan.is_first(first) && !is_other(first - 1) {
        first -= 1;
    }
    first
}

fn with_marks(scan: &Scan, mut first: usize) -> usize {
    while let Some(start) = first.checked_sub(1).and_then(|last| mark(scan, last)) {
        first = start;
    }
    first
}

/// Where `#[test]` or `@Test(...)` starts, if this is the last token of one.
fn mark(scan: &Scan, last: usize) -> Option<usize> {
    let mut i = last;
    loop {
        match scan.code(i) {
            // In Python, it can also stand between two values.
            "@" => return (scan.tongue() != Tongue::Python || scan.is_first(i)).then_some(i),
            ")" | "]" => {
                let open = scan.partner(i)?;
                if i == last && scan.before(open) == "#" {
                    return open.checked_sub(1);
                }
                i = open;
            }
            ";" | "," | "{" | "}" | "(" | "[" | "=" => return None,
            _ => {}
        }
        if scan.is_first(i) {
            return None;
        }
        i = i.checked_sub(1)?;
    }
}

fn last_of(scan: &Scan, first: usize, end: usize) -> usize {
    let closes = |i: usize| {
        let is_bracket = matches!(scan.code(i), ")" | "]" | "}");
        is_bracket && scan.partner(i).is_some_and(|open| open >= first)
    };
    let mut next = end;
    // A head without code.
    if scan.code(next) == "(" {
        next = scan.skip(next);
    }
    while closes(next) || scan.code(next) == "," && closes(next + 1) {
        next += 1;
    }
    if scan.code(next) == ";" {
        next += 1;
    }
    next.saturating_sub(1)
}
