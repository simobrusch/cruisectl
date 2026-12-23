//! Whether some code ends for sure before its last statement.

use super::scan::{Scan, Tongue};
use super::statements::{Fixed, Statement, is_idle, statements};

/// How deep a block in a block is followed.
const MAX_DEPTH: usize = 4;

/// The first statement that ends the code for sure, although more follows.
pub(super) fn leaves_early<'a>(scan: &Scan, statements: &'a [Statement]) -> Option<&'a Statement> {
    let at = statements.iter().position(|it| leaves(scan, it, 0))?;
    let is_try = scan.code(statements[at].from) == "try";
    // In Python these are statements of their own.
    let is_part = |it: &&Statement| matches!(scan.code(it.from), "except" | "else" | "finally");
    let parts = statements[at + 1..].iter().take_while(is_part).count();
    let rest = at + 1 + if is_try { parts } else { 0 };
    (!is_idle(scan, &statements[rest..])).then(|| &statements[at])
}

fn leaves(scan: &Scan, it: &Statement, depth: usize) -> bool {
    if scan.code(it.from) == "return" {
        return true;
    }
    if depth >= MAX_DEPTH {
        return false;
    }
    let block = match it.fixed(scan) {
        Some((Fixed::False, _)) => None,
        Some((_, block)) => Some(block),
        None => always_runs(scan, it),
    };
    let Some((from, to)) = block else {
        return false;
    };
    let word = scan.code(it.from);
    let inner = statements(scan, from, to);
    let Some(at) = inner.iter().position(|it| leaves(scan, it, depth + 1)) else {
        return false;
    };
    if it.has_label && breaks_out(scan, from, inner[at].to) {
        return false;
    }
    match word {
        // Whatever fails before the return leads somewhere else.
        "try" => is_idle(scan, &inner[..at]) && !calls(scan, &inner[at]),
        "loop" | "while" | "for" | "do" => !inner[..at].iter().any(|it| breaks(scan, it)),
        _ => true,
    }
}

/// The block of a statement that nothing keeps from running, such as `unsafe`.
fn always_runs(scan: &Scan, it: &Statement) -> Option<(usize, usize)> {
    let start = it.from + usize::from(scan.code(it.from) == "async");
    let word = scan.code(start);
    if scan.tongue() == Tongue::Python {
        let on_level = std::iter::successors(Some(start), |&i| Some(scan.skip(i)));
        let mut on_level = on_level.take_while(|&i| i < it.to);
        let colon = on_level.find(|&i| scan.code(i) == ":")?;
        return matches!(word, "try" | "with").then_some((colon + 1, it.to));
    }
    let head = scan.inside(start + 1);
    let is_endless = head.1 == head.0 + 2 && (head.0..head.1).all(|i| scan.code(i) == ";");
    let open = match word {
        "{" => start,
        "for" if is_endless => head.1 + 1,
        // `for {` is an endless loop of Go.
        "unsafe" | "loop" | "try" | "do" | "for" => start + 1,
        "synchronized" => head.1 + 1,
        _ => return None,
    };
    (scan.code(open) == "{").then(|| scan.inside(open))
}

fn calls(scan: &Scan, it: &Statement) -> bool {
    (it.from..it.to).any(|i| matches!(scan.code(i), "(" | "await"))
}

/// Whether something here goes to the label of a statement around it.
fn breaks_out(scan: &Scan, from: usize, to: usize) -> bool {
    let is_label = |i: usize| scan.code(i) == "'" || scan.is_word(i) && !scan.is_first(i);
    (from..to).any(|i| matches!(scan.code(i), "break" | "continue" | "goto") && is_label(i + 1))
}

/// Whether a loop can end here. One in the loop only ends itself.
fn breaks(scan: &Scan, it: &Statement) -> bool {
    let is_loop = matches!(scan.code(it.from), "loop" | "while" | "for" | "do");
    !is_loop
        && it.dead_block(scan).is_none()
        && (it.from..it.to).any(|i| matches!(scan.code(i), "break" | "goto"))
}
