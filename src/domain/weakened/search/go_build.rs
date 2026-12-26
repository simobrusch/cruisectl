//! The lines at the start of a file of Go that say when it is built.

use super::super::scan::Scan;
use super::runs::{MAX_DEPTH, Runs, TOO_DEEP};

const OTHER_LINE: Runs = Runs::Unknown("the line that says when it is built can't be read");

/// Whether a run of the tests builds this file.
pub(super) fn file(scan: &Scan) -> Runs {
    let head = scan.comments.iter().take_while(|comment| comment.next == 0);
    Runs::all(head.map(|comment| {
        let text = &scan.source[comment.start..comment.end];
        let old = text.strip_prefix("//").map(str::trim_start);
        let old = old.and_then(|text| text.strip_prefix("+build "));
        match (text.strip_prefix("//go:build "), old) {
            (Some(rule), _) => new_line(rule),
            (_, Some(rule)) => old_line(rule),
            _ => Runs::Always,
        }
    }))
}

/// Nobody sets `ignore`: it is the usual word to leave a file out.
fn tag(name: &str) -> Runs {
    let is_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
    match name {
        "ignore" => Runs::Never,
        "" => OTHER_LINE,
        _ if name.chars().all(is_name) => Runs::Sometimes,
        _ => OTHER_LINE,
    }
}

/// `linux,amd64 !windows`: a space is an "or", and a comma an "and".
fn old_line(rule: &str) -> Runs {
    let one = |name: &str| match name.strip_prefix('!') {
        Some(name) => tag(name).not(),
        None => tag(name),
    };
    let choices = rule.split_whitespace();
    let choices = choices.map(|all| Runs::all(all.split(',').map(one)));
    choices.fold(Runs::Never, Runs::or)
}

/// `(linux || darwin) && !cgo`
fn new_line(rule: &str) -> Runs {
    let mut rest = rule.trim();
    let runs = any(&mut rest, 0);
    if rest.is_empty() { runs } else { OTHER_LINE }
}

fn any(rest: &mut &str, depth: usize) -> Runs {
    let mut runs = all(rest, depth);
    while take(rest, "||") {
        runs = runs.or(all(rest, depth));
    }
    runs
}

fn all(rest: &mut &str, depth: usize) -> Runs {
    let mut runs = one(rest, depth);
    while take(rest, "&&") {
        runs = runs.and(one(rest, depth));
    }
    runs
}

fn one(rest: &mut &str, depth: usize) -> Runs {
    if depth > MAX_DEPTH {
        return TOO_DEEP;
    }
    if take(rest, "!") {
        return one(rest, depth + 1).not();
    }
    if take(rest, "(") {
        let runs = any(rest, depth + 1);
        return if take(rest, ")") { runs } else { OTHER_LINE };
    }
    let is_sign = |c: char| c.is_whitespace() || "()!&|".contains(c);
    let (name, after) = rest.split_at(rest.find(is_sign).unwrap_or(rest.len()));
    *rest = after.trim_start();
    tag(name)
}

fn take(rest: &mut &str, sign: &str) -> bool {
    let after = rest.strip_prefix(sign);
    if let Some(after) = after {
        *rest = after.trim_start();
    }
    after.is_some()
}
