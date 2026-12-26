//! Functions in the code of a test: closures, callbacks and those with a name. What
//! ends them doesn't end the test.

use super::super::scan::{Scan, Tongue};
use super::runs::{Range, back, on_level};

/// How many tokens can stand between what a function is given and its code.
const MAX_TYPES: usize = 64;

/// What follows the function that starts here, if one does. `code` is around it.
pub(super) fn end_of_function(scan: &Scan, i: usize, (from, to): Range) -> Option<usize> {
    let mut at = i;
    while matches!(scan.code(at), "async" | "move" | "static") && at + 1 < to {
        at += 1;
    }
    let start = match scan.tongue() {
        Tongue::Rust if scan.code(i) == "fn" => block(scan, i, to),
        Tongue::Rust => rust(scan, i, at, to),
        Tongue::Script => script(scan, at, to).or_else(|| method(scan, i, from)),
        Tongue::Go => go(scan, i, to),
        Tongue::Java if is_label(scan, i) => None,
        Tongue::Java => arrow(scan, i, to, "-").or_else(|| method(scan, i, from)),
        Tongue::Python if scan.code(i) == "def" => return Some(python(scan, i, to)),
        Tongue::Python => None,
    };
    let start = start.filter(|start| *start < to)?;
    if scan.code(start) == "{" && scan.partner(start).is_some() {
        return Some(scan.skip(start));
    }
    // One value: `|| 1` in `cards.unwrap_or_else(|| 1) + 2`.
    let close = scan.outer(i).and_then(|open| scan.partner(open));
    let to = close.map_or(to, |close| close.min(to));
    let mut tokens = on_level(scan, (start, to));
    let end = tokens.find(|&i| matches!(scan.code(i), "," | ";"));
    Some(end.unwrap_or(to))
}

/// Whether this belongs to `case 1, 2 -> { ... }`, which looks like a function of Java.
fn is_label(scan: &Scan, i: usize) -> bool {
    let mut words = std::iter::successors(Some(i), |&i| back(scan, i));
    let start = words
        .find(|&i| matches!(scan.code(i), "case" | "default" | ";" | "{") || scan.before(i) == "}");
    start.is_some_and(|start| matches!(scan.code(start), "case" | "default"))
}

/// The brace behind the head of a function.
fn block(scan: &Scan, i: usize, to: usize) -> Option<usize> {
    let mut behind = on_level(scan, (i, to)).take(MAX_TYPES);
    behind.find(|&i| scan.code(i) == "{")
}

/// The brace of `{ pays() { ... } }`, and not the one of `if (paid) { ... }`.
fn method(scan: &Scan, i: usize, from: usize) -> Option<usize> {
    if scan.code(i) != "{" || scan.before(i) != ")" || scan.is_first(i) {
        return None;
    }
    let name = scan.partner(i - 1)?.checked_sub(1)?;
    let heads = [
        "catch",
        "for",
        "if",
        "switch",
        "synchronized",
        "try",
        "while",
        "with",
        "await",
    ];
    let is_name = scan.is_word(name) && !heads.contains(&scan.code(name));
    (is_name && name >= from).then_some(i)
}

/// All lines of a function lie deeper than its first one.
fn python(scan: &Scan, i: usize, to: usize) -> usize {
    let column = scan.column(i);
    let is_behind = |at: &usize| scan.is_first(*at) && scan.column(*at) <= column;
    on_level(scan, (i + 1, to)).find(is_behind).unwrap_or(to)
}

/// `|x| ...`, `move || { ... }` and `async { ... }`
fn rust(scan: &Scan, i: usize, at: usize, to: usize) -> Option<usize> {
    if scan.code(at) == "{" {
        return (at > i && scan.code(i) == "async").then_some(at);
    }
    let before = i.saturating_sub(1);
    // `a | b` and `Some(1) | None`
    let is_operator =
        scan.is_word(before) || matches!(scan.code(before), ")" | "]" | "}" | "?" | "|");
    if scan.code(at) != "|" || at == i && is_operator {
        return None;
    }
    let mut behind = on_level(scan, (at + 1, to));
    let close = behind.find(|&i| scan.code(i) == "|")?;
    let has_type = scan.code(close + 1) == "-" && scan.code(close + 2) == ">";
    if !has_type {
        return Some(close + 1);
    }
    let mut behind = on_level(scan, (close, to)).take(MAX_TYPES);
    behind.find(|&i| scan.code(i) == "{")
}

/// `x => ...`, `(x) => { ... }`, `function (x) { ... }`
fn script(scan: &Scan, i: usize, to: usize) -> Option<usize> {
    if scan.code(i) != "function" {
        return arrow(scan, i, to, "=");
    }
    block(scan, i, to)
}

fn arrow(scan: &Scan, i: usize, to: usize, line: &str) -> Option<usize> {
    let is_arrow = |i: usize| scan.code(i) == line && scan.code(i + 1) == ">" && i < to;
    let end = match scan.code(i) {
        "(" => scan.skip(i),
        _ if scan.is_word(i) => i + 1,
        _ => return None,
    };
    if is_arrow(end) {
        return Some(end + 2);
    }
    // `(x): Promise<void> => ...`
    if scan.code(i) != "(" || scan.code(end) != ":" {
        return None;
    }
    let mut types = on_level(scan, (end, to)).take(MAX_TYPES);
    let arrow = types.find(|&i| is_arrow(i) || matches!(scan.code(i), ";" | "," | "?"))?;
    is_arrow(arrow).then_some(arrow + 2)
}

/// `func(x int) (int, error) { ... }`
fn go(scan: &Scan, i: usize, to: usize) -> Option<usize> {
    if scan.code(i) != "func" || scan.code(i + 1) != "(" {
        return None;
    }
    let mut at = scan.skip(i + 1);
    for _ in 0..MAX_TYPES {
        match scan.code(at) {
            "interface" | "struct" if scan.code(at + 1) == "{" => at = scan.skip(at + 1),
            "{" => return Some(at),
            "," | ";" | "=" | "" => return None,
            _ if scan.is_first(at) || at >= to => return None,
            _ => at = scan.skip(at),
        }
    }
    None
}
