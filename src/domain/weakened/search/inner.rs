//! Functions in the code of a test: closures, callbacks and those with a name. What
//! ends them doesn't end the test.
//!
//! Only what is between the braces of a function is left out. Its head, and one that is
//! only a value, are read like all other code: `|x| return` is a doubt.

use super::super::scan::{Scan, Tongue};
use super::runs::{back, on_level};

/// How many tokens can stand between what a function is given and its code.
const MAX_TYPES: usize = 64;
/// Words before a round bracket that belongs to no function.
const HEADS: [&str; 10] = [
    "await",
    "catch",
    "for",
    "if",
    "return",
    "switch",
    "synchronized",
    "try",
    "while",
    "with",
];

/// Words of Go that never belong to a type.
const OF_GO: [&str; 8] = [
    "case", "else", "for", "go", "if", "range", "return", "switch",
];

/// What follows a function whose code starts here.
pub(super) fn end_of_function(scan: &Scan, i: usize) -> Option<usize> {
    if scan.tongue() == Tongue::Python {
        return (scan.code(i) == "def").then(|| python(scan, i));
    }
    let is_function = scan.code(i) == "{"
        && match scan.tongue() {
            Tongue::Rust => rust(scan, i),
            Tongue::Script => !scan.is_first(i) && (is_arrow(scan, i, "=") || script(scan, i)),
            Tongue::Go => go(scan, i),
            Tongue::Java => java(scan, i) || method(scan, i),
            Tongue::Python => false,
        };
    (is_function && scan.partner(i).is_some()).then(|| scan.skip(i))
}

/// All lines of a function lie deeper than its first one.
fn python(scan: &Scan, i: usize) -> usize {
    let column = scan.column(i);
    let is_behind = |at: &usize| scan.is_first(*at) && scan.column(*at) <= column;
    let end = scan.tokens.len();
    on_level(scan, (i + 1, end)).find(is_behind).unwrap_or(end)
}

/// The tokens before a brace on its level, from the last to the first.
fn before<'s>(scan: &'s Scan, open: usize) -> impl Iterator<Item = usize> + 's {
    let tokens = std::iter::successors(back(scan, open), |&i| back(scan, i));
    tokens.take(MAX_TYPES)
}

/// `|x| {`, `async move {` and `fn pays() -> u8 {`
fn rust(scan: &Scan, open: usize) -> bool {
    if scan.before(open) == "|" {
        // `a || {` and `A | B => {` look the same, so only what surely starts a value
        // counts.
        let start = before(scan, open).skip(1).find(|&i| scan.code(i) == "|");
        return start
            .is_some_and(|i| matches!(scan.before(i), "(" | "," | "=" | "&" | "move" | "static"));
    }
    let word = open - usize::from(scan.before(open) == "move");
    if scan.before(word) == "async" {
        // `r#async` is only a name.
        return !scan.source[..scan.tokens[word - 1].start].ends_with('#');
    }
    let mut head = before(scan, open);
    let start = head.find(|&i| matches!(scan.code(i), "fn" | ";" | "{" | "="));
    // `let check: fn(u8) -> bool` has no name there.
    start.is_some_and(|i| scan.code(i) == "fn" && scan.is_word(i + 1))
}

/// `=> {` and `-> {`
fn is_arrow(scan: &Scan, open: usize, line: &str) -> bool {
    open > 1 && scan.before(open) == ">" && scan.code(open - 2) == line
}

/// `function (x) {`, `async function* pays(x) {` and `{ pays() { ... } }`
fn script(scan: &Scan, open: usize) -> bool {
    let Some(given) = back(scan, open).filter(|&i| scan.code(i) == "(") else {
        return false;
    };
    matches!(scan.before(given), "function" | "*") || method(scan, open)
}

/// The brace of `pays() {`, and not the one of `if (paid) {`.
fn method(scan: &Scan, open: usize) -> bool {
    let given = back(scan, open).filter(|&i| scan.code(i) == "(");
    let name = given.and_then(|given| given.checked_sub(1));
    name.is_some_and(|name| {
        scan.is_word(name) && !HEADS.contains(&scan.code(name)) && !scan.is_first(open)
    })
}

/// `x -> {` and `(x, y) -> {`, but not `case 1 -> {`
fn java(scan: &Scan, open: usize) -> bool {
    let start = open.checked_sub(2).and_then(|arrow| back(scan, arrow));
    let Some(start) = start.filter(|_| is_arrow(scan, open, "-")) else {
        return false;
    };
    let is_argument = matches!(scan.before(start), "(" | ",")
        && scan
            .outer(start)
            .is_some_and(|around| scan.code(around) == "(");
    is_argument || scan.before(start) == "="
}

/// `func(x int) (int, error) {`
fn go(scan: &Scan, open: usize) -> bool {
    let mut later = open;
    for i in before(scan, open) {
        if scan.is_first(later) {
            return false;
        }
        match scan.code(i) {
            "func" => return scan.code(i + 1) == "(",
            "{" if matches!(scan.before(i), "interface" | "struct") => {}
            "(" | "[" | "*" | "." | "<" | "-" => {}
            word if scan.is_word(i) && !OF_GO.contains(&word) => {}
            _ => return false,
        }
        later = i;
    }
    false
}
