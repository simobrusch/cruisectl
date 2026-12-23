//! Code of JavaScript and Go that never runs: behind `if (false)`, or in a
//! function that nobody calls.

use std::collections::{BTreeMap, HashMap};

use super::choices::{Dead, behind_choice, behind_value};
use super::collector::{Collector, first_and_last};
use super::scan::{Scan, Tongue};
use super::statements::{Fixed, fixed, for_nothing, statement_end};

/// How many parts can stand between the name of a function and its code.
const MAX_HEAD: usize = 16;
/// How many parts are read of a function without braces.
const MAX_VALUE: usize = 200;

/// Marks all code that never runs. If that takes too long, it stops at once, and
/// the collector says so for the whole file.
pub(super) fn unreached(found: &mut Collector, scan: &Scan) {
    let is_script = scan.tongue() == Tongue::Script;
    let uses = first_and_last(scan);
    let mut searched = Searched::default();
    for i in 0..scan.tokens.len() {
        // What lies in dead code is dead, so nothing is searched twice.
        if searched.has(i) {
            continue;
        }
        let dead = match scan.code(i) {
            "if" | "while" | "for" if is_script => after_condition(scan, i),
            "if" | "for" if !is_script => {
                let open = (i + 1..i + MAX_HEAD).find(|&i| scan.code(i) == "{");
                open.map_or(Dead::NONE, |open| {
                    let value = value_of(scan, i, (i + 1, open));
                    value.map_or(Dead::NONE, |value| of_block(scan, value, open))
                })
            }
            "&" | "|" if is_script => behind_value(scan, i),
            "?" if is_script => behind_choice(scan, i),
            "function" | "const" | "let" | "var" if is_script => unused(scan, i, &uses),
            _ => Dead::NONE,
        };
        if !found.may_read(dead.searched) {
            return;
        }
        if let Some((from, to)) = dead.range {
            if dead.searched > 0 {
                searched.0.insert(from, to);
            }
            found.dead(from, to);
        }
    }
}

/// Dead code whose end was searched word by word. Blocks are not here: a bracket
/// knows its other half.
#[derive(Default)]
struct Searched(BTreeMap<usize, usize>);

impl Searched {
    fn has(&self, i: usize) -> bool {
        let last = self.0.range(..=i).next_back();
        last.is_some_and(|(_, to)| i < *to)
    }
}

/// The value of the condition behind `if`, `while` or `for`, if that is always
/// the same.
fn value_of(scan: &Scan, at: usize, (from, to): (usize, usize)) -> Option<Fixed> {
    if scan.code(at) == "for" && for_nothing(scan, from, to) {
        return Some(Fixed::False);
    }
    let is_loop = scan.code(at) == "for" && scan.tongue() == Tongue::Script;
    fixed(scan, from, to).filter(|_| !is_loop)
}

/// `if (false) ...` and `while (false) ...`, or what follows the `else` of
/// `if (true)`.
fn after_condition(scan: &Scan, at: usize) -> Dead {
    let open = at + 1;
    if scan.code(open) != "(" || scan.code(at) == "while" && ends_do(scan, at) {
        return Dead::NONE;
    }
    let (from, to) = scan.inside(open);
    let Some(value) = value_of(scan, at, (from, to)) else {
        return Dead::NONE;
    };
    if scan.code(to + 1) == "{" {
        return of_block(scan, value, to + 1);
    }
    if value == Fixed::True {
        return Dead::NONE;
    }
    Dead::searched(to + 1, statement_end(scan, at, scan.tokens.len()))
}

/// Whether this `while` belongs to `do { ... } while (...)`.
fn ends_do(scan: &Scan, at: usize) -> bool {
    let close = at.checked_sub(1).filter(|&i| scan.code(i) == "}");
    let open = close.and_then(|close| scan.partner(close));
    open.is_some_and(|open| scan.before(open) == "do")
}

fn of_block(scan: &Scan, value: Fixed, open: usize) -> Dead {
    if value != Fixed::True {
        return Dead::block(scan.inside(open));
    }
    let end = scan.skip(open);
    if scan.code(end) != "else" {
        return Dead::NONE;
    }
    if scan.code(end + 1) == "{" {
        return Dead::block(scan.inside(end + 1));
    }
    Dead::searched(end + 1, statement_end(scan, end + 1, scan.tokens.len()))
}

/// The code of a function that nobody calls.
fn unused(scan: &Scan, i: usize, uses: &HashMap<&str, (usize, usize)>) -> Dead {
    let is_function = scan.code(i) == "function";
    let from = if is_function && is_declared(scan, i) {
        i + 2
    } else if !is_function && scan.code(i + 2) == "=" {
        i + 3
    } else {
        return Dead::NONE;
    };
    let uses = uses.get(scan.code(i + 1));
    match body_of(scan, from) {
        Some(dead) if !is_used(scan, uses, (i, dead.end())) => dead,
        // It was read all the same.
        Some(dead) => Dead {
            range: None,
            ..dead
        },
        None => Dead::NONE,
    }
}

/// Whether a function has its name for all, and is not a value.
fn is_declared(scan: &Scan, i: usize) -> bool {
    let start = i - usize::from(scan.before(i) == "async");
    matches!(scan.before(start), "" | ";" | "{" | "}" | ")") || scan.tokens[start].is_first
}

/// Whether a name is used outside of its function.
fn is_used(scan: &Scan, uses: Option<&(usize, usize)>, (at, end): (usize, usize)) -> bool {
    let is_shared = scan.before(at) == "export";
    // A function without a name is given to something.
    is_shared || uses.is_none_or(|(first, last)| *first < at || *last >= end)
}

/// The code of a function whose head starts here.
fn body_of(scan: &Scan, from: usize) -> Option<Dead> {
    let is_named = scan.before(from) != "=";
    let from = from + usize::from(scan.code(from) == "async");
    let is_function = is_named || scan.code(from) == "function";
    let on_level = std::iter::successors(Some(from), |&i| Some(scan.skip(i)));
    let mut is_arrow = false;
    for i in on_level.take(MAX_HEAD) {
        match scan.code(i) {
            "{" if is_arrow || is_function => return Some(Dead::block(scan.inside(i))),
            "=" if scan.code(i + 1) == ">" => is_arrow = true,
            ">" if is_arrow => {}
            _ if is_arrow => {
                let end = scan.tokens.len().min(i + MAX_VALUE);
                return Some(Dead::searched(i, statement_end(scan, i, end)));
            }
            ";" => return None,
            _ => {}
        }
    }
    None
}
