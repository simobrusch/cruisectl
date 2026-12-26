//! Functions that are values, and calls of functions, in JavaScript, Go and Java.

use super::super::scan::{Scan, Tongue};
use super::runs::{Range, back, on_level};

/// How many names behind dots a call can have.
const MAX_WORDS: usize = 32;
/// How many tokens the types of a call can have: `each<Card>(...)`.
const MAX_TYPES: usize = 64;

/// `t => t.is(1)`, `async function pays(t) { ... }`, `func(t *testing.T) { ... }`
pub(super) struct Function {
    /// What it is given, without the brackets around it.
    pub given: Range,
    pub code: Range,
}

/// The function that is all of this value.
pub(super) fn function(scan: &Scan, (from, to): Range) -> Option<Function> {
    let from = from + usize::from(scan.code(from) == "async" && from + 1 < to);
    let mut tokens = on_level(scan, (from, to));
    if matches!(scan.code(from), "function" | "func") {
        let head = tokens.by_ref().find(|&i| scan.code(i) == "(")?;
        let open = tokens.find(|&i| scan.code(i) == "{")?;
        return (scan.skip(open) == to).then(|| Function {
            given: scan.inside(head),
            code: scan.inside(open),
        });
    }
    let is_arrow = |i: usize| matches!(scan.code(i), "=" | "-") && scan.code(i + 1) == ">";
    let arrow = tokens.find(|&i| is_arrow(i))?;
    let given = match scan.code(from) {
        "(" => scan.inside(from),
        _ if from + 1 == arrow => (from, arrow),
        _ => return None,
    };
    let start = arrow + 2;
    let code = if scan.code(start) == "{" && scan.skip(start) == to {
        scan.inside(start)
    } else {
        (start, to)
    };
    (start < to).then_some(Function { given, code })
}

/// What a bracket calls, such as `it.each([1])` before `('pays', ...)`.
pub(super) struct Callee<'a> {
    /// Its first token.
    pub start: usize,
    /// All its names, without what is given to them.
    pub words: Vec<&'a str>,
}

impl<'a> Callee<'a> {
    pub(super) fn of(scan: &Scan<'a>, open: usize) -> Option<Self> {
        let mut words = Vec::new();
        let mut i = open;
        while words.len() < MAX_WORDS {
            i = behind_types(scan, i);
            i = back(scan, i)?;
            if scan.is_text(i) {
                i = template_start(scan, i);
                continue;
            }
            let is_bracket = matches!(scan.code(i), "(" | "[");
            if is_bracket {
                // `it.each<Card>([1])`
                let end = behind_types(scan, i);
                if scan.is_word(end.checked_sub(1)?) || ends_value(scan, i) {
                    continue;
                }
            }
            if !is_bracket && !scan.is_word(i) {
                return None;
            }
            words.push(scan.code(i));
            if scan.before(i) != "." {
                words.reverse();
                return Some(Self { start: i, words });
            }
            i -= 1;
            i -= usize::from(scan.before(i) == "?");
        }
        None
    }

    pub(super) fn last(&self) -> &'a str {
        self.words.last().copied().unwrap_or_default()
    }
}

/// The first text of a template that has code in it.
fn template_start(scan: &Scan, end: usize) -> usize {
    let mut i = end;
    while scan.before(i) == "}"
        && let Some(hole) = back(scan, i)
        && scan.is_text(hole.saturating_sub(1))
    {
        i = hole - 1;
    }
    i
}

/// Whether a value ends before this bracket, so that it belongs to it.
fn ends_value(scan: &Scan, i: usize) -> bool {
    let before = i.saturating_sub(1);
    let is_value = matches!(scan.code(before), ")" | "]") || scan.is_text(before);
    is_value && !scan.is_first(i)
}

/// Where the types start that end before a token.
fn behind_types(scan: &Scan, i: usize) -> usize {
    if scan.before(i) != ">" || scan.tongue() == Tongue::Go {
        return i;
    }
    let mut depth = 0;
    for at in (0..i).rev().take(MAX_TYPES) {
        match scan.code(at) {
            ">" if scan.before(at) != "=" => depth += 1,
            "<" => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return at;
        }
    }
    i
}
