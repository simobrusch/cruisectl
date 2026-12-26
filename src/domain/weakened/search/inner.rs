//! Functions in the code of a test: closures, callbacks and those with a name. What
//! ends them doesn't end the test, and not all of them surely run.

use super::super::scan::{Scan, Tongue};
use super::functions::Callee;
use super::runs::{Range, on_level};

/// How many tokens can stand between what a function is given and its code.
const MAX_TYPES: usize = 64;

/// What becomes of a function.
#[derive(Clone, Copy, Debug)]
pub(super) enum Use<'a> {
    /// It is called where it stands.
    Called,
    /// `forEach(...)`, by the first and the last name of what is called.
    Given(&'a str, &'a str),
    /// `const check = ...`
    Named(&'a str),
    Unknown,
}

pub(super) struct Inner<'a> {
    pub code: Range,
    /// Whether its code is one value and no list of statements.
    pub is_value: bool,
    /// What follows it.
    pub end: usize,
    pub is_async: bool,
    pub used: Use<'a>,
}

/// The function that starts here. `open` is the bracket around it.
pub(super) fn inner<'a>(
    scan: &Scan<'a>,
    i: usize,
    to: usize,
    open: Option<usize>,
) -> Option<Inner<'a>> {
    let mut at = i;
    while matches!(scan.code(at), "async" | "move" | "static") && at + 1 < to {
        at += 1;
    }
    let is_async = scan.code(i) == "async";
    let start = match scan.tongue() {
        Tongue::Rust => rust(scan, i, at, to),
        Tongue::Script => script(scan, at, to),
        Tongue::Go => go(scan, i, to),
        Tongue::Java => arrow(scan, i, to, "-"),
        Tongue::Python => None,
    };
    let start = start.filter(|start| *start < to)?;
    let is_block = scan.code(start) == "{" && scan.partner(start).is_some();
    let end = if is_block {
        scan.skip(start)
    } else {
        let mut tokens = on_level(scan, (start, to));
        let end = tokens.find(|&i| matches!(scan.code(i), "," | ";"));
        end.unwrap_or(to)
    };
    Some(Inner {
        code: if is_block {
            scan.inside(start)
        } else {
            (start, end)
        },
        is_value: !is_block,
        end,
        is_async,
        used: used(scan, i, end, open),
    })
}

fn used<'a>(scan: &Scan<'a>, i: usize, end: usize, open: Option<usize>) -> Use<'a> {
    let is_all = |open: &usize| i == open + 1 && scan.partner(*open) == Some(end);
    // `func() { ... }()` and `(() => { ... })()`
    if scan.code(end) == "(" && scan.tongue() == Tongue::Go
        || open.as_ref().is_some_and(is_all) && scan.code(end + 1) == "("
    {
        return Use::Called;
    }
    if scan.before(i) == "=" {
        let name = i.saturating_sub(if scan.tongue() == Tongue::Go { 3 } else { 2 });
        return Use::Named(scan.code(name));
    }
    let callee = open.filter(|open| scan.code(*open) == "(");
    match callee.and_then(|open| Callee::of(scan, open)) {
        Some(callee) => Use::Given(callee.words[0], callee.last()),
        None => Use::Unknown,
    }
}

/// `|x| ...`, `move || { ... }` and `async { ... }`
fn rust(scan: &Scan, i: usize, at: usize, to: usize) -> Option<usize> {
    if scan.code(at) == "{" {
        return (at > i && scan.code(i) == "async").then_some(at);
    }
    let before = i.saturating_sub(1);
    let is_operator = scan.is_word(before)
        && !matches!(scan.code(before), "return" | "in" | "else" | "break")
        || scan.is_text(before)
        || matches!(scan.code(before), ")" | "]" | "}" | "?" | "|");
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
    let mut behind = on_level(scan, (i, to)).take(MAX_TYPES);
    behind.find(|&i| scan.code(i) == "{")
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
