//! Tests of JavaScript that get a function to skip themselves.

use super::WeakKind;
use super::call::MAX_OPTIONS;
use super::collector::Collector;
use super::reading::{ALL_RULES, Mark};
use super::scan::Scan;
use super::statements::{Fixed, fixed};

/// The name for `skip` in `({ skip }) => ...` or `({ skip: later }) => ...`.
pub(super) fn given_skip<'a>(scan: &Scan<'a>, args: &[(usize, usize)]) -> Option<&'a str> {
    args.iter().find_map(|(from, to)| {
        let on_level = std::iter::successors(Some(*from), |&i| Some(scan.skip(i)));
        // `async function name(`
        let mut head = on_level.take(4).take_while(|i| i < to);
        let open = head.find(|&i| scan.code(i) == "(")?;
        if scan.code(open + 1) != "{" {
            return None;
        }
        let (from, to) = scan.inside(open + 1);
        let given = scan.parts(from, to).into_iter().take(MAX_OPTIONS);
        let mut skips = given.filter(|(from, _)| scan.code(*from) == "skip");
        let (from, to) = skips.next()?;
        let is_renamed = scan.code(from + 1) == ":" && from + 2 < to;
        Some(scan.code(if is_renamed { from + 2 } else { from }))
    })
}

/// Marks each `skip()` in a test that is given this function.
pub(super) fn skips(found: &mut Collector, scan: &Scan, (from, to): (usize, usize), skip: &str) {
    let is_call = |i: &usize| {
        let before = scan.before(*i);
        scan.code(*i) == skip && scan.code(i + 1) == "(" && !matches!(before, "." | "function")
    };
    for i in (from..to).filter(is_call) {
        let (first, end) = scan.inside(i + 1);
        let given = scan.parts(first, end).first().copied();
        // Only a text is a reason, and no condition.
        let condition = given.filter(|(from, _)| !scan.is_text(*from));
        let rule = match condition.map(|(from, to)| (fixed(scan, from, to), from, to)) {
            Some((Some(Fixed::False), ..)) => continue,
            Some((None, from, to)) => scan.plain(from, to),
            _ => scan.condition_around(i).unwrap_or_else(|| ALL_RULES.into()),
        };
        let text = scan.slice(i, end + 1);
        let mark = Mark::new(WeakKind::TestSkipped, "skip", scan.line(i), text);
        found.mark_inside(i, mark.with_rule(&rule));
    }
}
