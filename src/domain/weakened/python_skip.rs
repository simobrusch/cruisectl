//! What skips tests in Python.

use std::collections::HashMap;

use super::WeakKind;
use super::reading::{ALL_RULES, Mark};
use super::scan::Scan;

/// The tool of the marks for a tag that says when a test runs.
pub(super) const TAG: &str = "mark";

/// Tags that a run often leaves out.
const TAGS: [&str; 12] = [
    "slow",
    "integration",
    "manual",
    "nightly",
    "network",
    "external",
    "expensive",
    "long",
    "performance",
    "benchmark",
    "e2e",
    "online",
];

const SKIPS: [&str; 9] = [
    "skip",
    "skipif",
    "xfail",
    "importorskip",
    "skipTest",
    "SkipTest",
    "skipIf",
    "skipUnless",
    "expectedFailure",
];

/// Other names for the functions that skip, from `import skip as s`.
pub(super) type Names<'a> = HashMap<&'a str, &'a str>;

pub(super) fn names<'a>(scan: &Scan<'a>) -> Names<'a> {
    (0..scan.tokens.len())
        .filter(|&i| scan.code(i) == "as" && SKIPS.contains(&scan.before(i)))
        .map(|i| (scan.code(i + 1), scan.before(i)))
        .collect()
}

pub(super) fn skip(scan: &Scan, i: usize, names: &Names) -> Option<Mark> {
    let own = names.get(scan.code(i)).filter(|_| scan.before(i) != "as");
    let word = own.copied().unwrap_or(scan.code(i));
    if TAGS.contains(&word) && scan.before(i) == "." && scan.code(i.saturating_sub(2)) == "mark" {
        let text = scan.slice(i - 2, i + 1);
        let mark = Mark::new(WeakKind::TestSkipped, TAG, scan.line(i), text);
        return Some(mark.with_rule(word));
    }
    let mark = |tool, end| {
        let text = scan.slice(i.saturating_sub(2), end);
        Mark::new(WeakKind::TestSkipped, tool, scan.line(i), text)
    };
    if word == "__test__" && scan.code(i + 1) == "=" && scan.code(i + 2) == "False" {
        return Some(mark("__test__", i + 3));
    }
    if word == "parametrize" && has_no_cases(scan, i) {
        return Some(mark("cases", scan.skip(i + 1)));
    }
    let (tool, conditions) = match word {
        "skip" | "skipTest" | "SkipTest" => ("skip", 0),
        "expectedFailure" => ("xfail", 0),
        "xfail" | "skipif" | "importorskip" => (word_of(word), usize::MAX),
        "skipIf" | "skipUnless" => (word_of(word), 1),
        _ => return None,
    };
    let has_args = scan.code(i + 1) == "(";
    let is_named = own.is_some() || scan.before(i) == "." || scan.before(i) == "@";
    let is_own = scan.before(i) == "def";
    let (from, to) = scan.inside(i + 1);
    // `query.skip(10)`
    let first = scan.code(from);
    let is_other = word == "skip" && has_args && first.starts_with(|c: char| c.is_ascii_digit());
    if is_own || !has_args && !is_named && word != "SkipTest" || is_other {
        return None;
    }
    let end = if has_args { to + 1 } else { i + 1 };
    if !has_args || conditions == 0 {
        return Some(mark(tool, end));
    }
    let rules: Vec<_> = scan
        .parts(from, to)
        .into_iter()
        .take(conditions)
        .filter(|(from, _)| scan.code(*from) != "reason")
        .map(|(from, to)| scan.plain(from, to))
        .collect();
    let rule = if rules.is_empty() {
        ALL_RULES.into()
    } else {
        rules.join(", ")
    };
    Some(mark(tool, end).with_rule(&rule))
}

fn word_of(word: &str) -> &'static str {
    match word {
        "xfail" => "xfail",
        "importorskip" => "importorskip",
        "skipUnless" => "skipUnless",
        _ => "skipif",
    }
}

/// `parametrize("x", [])`
pub(super) fn has_no_cases(scan: &Scan, i: usize) -> bool {
    if scan.code(i + 1) != "(" {
        return false;
    }
    let (from, to) = scan.inside(i + 1);
    let parts = scan.parts(from, to);
    let named = parts
        .iter()
        .find(|(from, _)| scan.code(*from) == "argvalues");
    let cases = match (named, parts.get(1)) {
        (Some((from, to)), _) => (from + 2, *to),
        (None, Some(cases)) => *cases,
        _ => return false,
    };
    let from = cases.0 + usize::from(matches!(scan.code(cases.0), "list" | "tuple" | "set"));
    from + 2 == cases.1 && scan.partner(from) == Some(from + 1)
}
