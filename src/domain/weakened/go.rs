//! What weakens checks in Go.

use std::collections::HashSet;

use super::WeakKind;
use super::collector::{Collector, WHOLE, is_in};
use super::comments::{Marker, Reach, Rules, lines, marks_in};
use super::go_functions::{benchmarks, has_no_output};
use super::go_main::{Hides, hides_result};
use super::go_tables::{Shared, tables};
use super::names::is_folder_of_tests;
use super::reading::{
    About, Effect, Language, Mark, Place, Reading, Start, extension, file_name, folders,
};
use super::scan::{Lost, Scan, Tongue, without_quotes};
use super::unreached::unreached;

pub(super) struct Go;

/// How many brackets around a place are followed.
const MAX_DEPTH: usize = 64;
/// How many tokens the head of a function can have.
const MAX_HEAD: usize = 200;

const LINT_OFF: [Marker; 7] = [
    lint(
        "revive:disable-next-line",
        "revive",
        Reach::Line,
        Rules::Marked,
    ),
    lint("revive:disable", "revive", Reach::Rest, Rules::Marked),
    lint("revive:enable", "revive", Reach::End, Rules::Marked),
    lint("nolint", "nolint", Reach::Line, Rules::Marked),
    lint("lint:ignore", "staticcheck", Reach::Line, Rules::Word),
    lint("lint:file-ignore", "staticcheck", Reach::File, Rules::Word),
    lint("#nosec", "gosec", Reach::Line, Rules::None),
];

const fn lint(start: &'static str, tool: &'static str, reach: Reach, rules: Rules) -> Marker {
    Marker {
        start,
        kind: WeakKind::LintOff,
        tool,
        reach,
        rules,
    }
}

/// `pay_windows_test.go` only runs on Windows. These are the systems and
/// processors that Go knows.
const ONLY_FOR: [&str; 34] = [
    "aix",
    "android",
    "darwin",
    "dragonfly",
    "freebsd",
    "illumos",
    "ios",
    "js",
    "linux",
    "netbsd",
    "openbsd",
    "plan9",
    "solaris",
    "wasip1",
    "windows",
    "hurd",
    "nacl",
    "zos",
    "386",
    "amd64",
    "arm",
    "arm64",
    "loong64",
    "mips",
    "mips64",
    "mips64le",
    "mipsle",
    "ppc64",
    "ppc64le",
    "riscv64",
    "s390x",
    "wasm",
    "sparc64",
    "riscv",
];

impl Language for Go {
    fn tongue(&self) -> Tongue {
        Tongue::Go
    }

    fn reads(&self, path: &str) -> bool {
        extension(path) == "go"
    }

    fn place(&self, path: &str) -> Place {
        let is_ignored = |part: &str| part.starts_with(['_', '.']);
        let name = file_name(path);
        let in_ignored = folders(path).any(|part| is_ignored(part) || part == "testdata");
        if name.ends_with("_test.go") && !is_ignored(name) && !in_ignored {
            Place::TestName
        } else if folders(path).any(is_folder_of_tests) {
            Place::TestFolder
        } else {
            Place::Elsewhere
        }
    }

    fn read(&self, scan: &Scan, path: &str) -> Result<Reading, Lost> {
        if let Some(lost) = scan.unbalanced {
            return Err(lost);
        }
        let mut found = Collector::new(scan, is_assertion);
        for comment in &scan.comments {
            for (line, piece) in lines(scan.source, comment) {
                marks_in(&mut found, piece, &LINT_OFF, comment, line);
            }
        }
        let place = self.place(path);
        if place == Place::TestName {
            unreached(&mut found, scan);
            let dead = found.dead_code();
            let shared = Shared::of(scan, &dead);
            let benchmarks = benchmarks(scan);
            for i in 0..scan.tokens.len() {
                match scan.code(i) {
                    "func" if scan.outer(i).is_none() => {
                        if let Some(body) = function(&mut found, scan, i, &dead) {
                            tables(&mut found, scan, &shared, &dead, body);
                        }
                    }
                    "Run" => part(&mut found, scan, i),
                    // It doesn't run with the tests anyway.
                    "Short" if !is_in(&benchmarks, i) => short(&mut found, scan, i),
                    _ => {}
                }
            }
            found.reading.full = shared.full();
            constraints(&mut found, scan, path);
        }
        // A file next to the tests can have a function that skips them.
        if place != Place::Elsewhere {
            let testers = testers(scan);
            for i in 0..scan.tokens.len() {
                let is_skip = matches!(scan.code(i), "Skip" | "SkipNow" | "Skipf");
                if is_skip && is_called_on_tester(scan, i, &testers) {
                    skip(&mut found, scan, i);
                }
            }
        }
        found.finish()
    }
}

/// The code of a test comes back.
fn function<'a>(
    found: &mut Collector<'a>,
    scan: &Scan<'a>,
    i: usize,
    dead: &[(usize, usize)],
) -> Option<(usize, usize)> {
    let name_at = if scan.code(i + 1) == "(" {
        scan.skip(i + 1)
    } else {
        i + 1
    };
    let name = scan.code(name_at);
    let open = scan.skip(name_at + 1);
    let body = (scan.code(name_at + 1) == "(" && scan.code(open) == "{").then(|| scan.inside(open));
    let line = scan.line(i);
    if name == "TestMain" {
        let m = scan.code(name_at + 2);
        let hides = body.map_or(Hides::No, |body| hides_result(scan, dead, body, m));
        if hides != Hides::No {
            let text = scan.slice(i, body.map_or(open, |(_, end)| end + 1));
            let mark = Mark::new(WeakKind::TestSkipped, "TestMain", line, text);
            let mark = mark.starting(Start::Item(i));
            found.mark(if hides == Hides::Unsure {
                mark.with_effect(Effect::Unsure)
            } else {
                mark
            });
        }
        return None;
    }
    if !is_test(name) || name.starts_with("Example") && has_no_output(scan, body) {
        return None;
    }
    let end = body.map_or(name_at + 1, |(_, end)| end);
    found.test(name, line, (i, end), body);
    found.group(name, body);
    body
}

/// Go runs `TestPay` and `Test_pay`, but not `Testpay`.
pub(super) fn is_test(name: &str) -> bool {
    ["Test", "Fuzz", "Example"]
        .iter()
        .filter_map(|start| name.strip_prefix(start))
        .any(|rest| !rest.starts_with(char::is_lowercase))
}

/// `t.Run("name", ...)`
fn part(found: &mut Collector, scan: &Scan, i: usize) {
    if scan.before(i) != "." || scan.code(i + 1) != "(" {
        return;
    }
    let is_named = scan.is_text(i + 2) && scan.code(i + 3) == ",";
    let (from, to) = scan.inside(i + 1);
    if is_named {
        let on_level = std::iter::successors(Some(from + 2), |&i| Some(scan.skip(i)));
        let open = on_level
            .take_while(|&i| i < to)
            .find(|&i| scan.code(i) == "{");
        let body = open.map_or((from + 2, to), |open| scan.inside(open));
        let name = without_quotes(scan.text(from));
        found.test(name, scan.line(i), (from, to), Some(body));
        found.group(name, Some(body));
    } else {
        found.reading.made.push((from, to));
    }
}

/// The names of values from `testing`, such as `t *testing.T`.
pub(super) fn testers<'a>(scan: &Scan<'a>) -> HashSet<&'a str> {
    let mut names = HashSet::new();
    for i in 0..scan.tokens.len() {
        let after = i + 1 + usize::from(scan.code(i + 1) == "*");
        let is_type = scan.code(after) == "testing"
            && scan.code(after + 1) == "."
            && matches!(scan.code(after + 2), "T" | "B" | "F" | "TB");
        // `c := quicktest.New(t)`
        let made = [1, 2, 4, 5, 6].map(|next| scan.code(i + next));
        let is_made = made == [":", "=", ".", "New", "("] && names.contains(scan.code(i + 7));
        if scan.is_word(i) && (is_type || is_made) {
            names.insert(scan.code(i));
        }
    }
    names
}

/// `t.Skip()` and `s.T().Skip()`, but not `reader.Skip()`
fn is_called_on_tester(scan: &Scan, i: usize, testers: &HashSet<&str>) -> bool {
    let before = |back: usize| i.checked_sub(back).map_or("", |i| scan.code(i));
    let is_given = [2, 3, 4].map(before) == [")", "(", "T"];
    before(1) == "." && (testers.contains(before(2)) || is_given)
}

fn skip(found: &mut Collector, scan: &Scan, i: usize) {
    if scan.code(i + 1) == "(" {
        let text = scan.slice(i.saturating_sub(2), scan.skip(i + 1));
        let mark = Mark::new(WeakKind::TestSkipped, "skip", scan.line(i), text);
        let mark = match scan.condition_around(i) {
            Some(condition) => mark.with_rule(&condition),
            None => mark,
        };
        found.mark_inside(i, mark.about(function_around(scan, i)));
    }
}

/// `testing.Short()`, unless it only guards a skip, which is found by itself.
fn short(found: &mut Collector, scan: &Scan, i: usize) {
    let owner = i.checked_sub(2).map_or("", |i| scan.code(i));
    if owner != "testing" || scan.before(i) != "." || scan.code(i + 1) != "(" {
        return;
    }
    let guards_skip = (i + 3..i + 9).any(|i| scan.code(i).starts_with("Skip"));
    if !guards_skip {
        let text = scan.slice(i.saturating_sub(2), i + 3);
        let mark = Mark::new(WeakKind::TestSkipped, "Short", scan.line(i), text);
        found.mark_inside(i, mark.about(function_around(scan, i)));
    }
}

/// `func size` for a place outside of all tests.
fn function_around(scan: &Scan, i: usize) -> About {
    let around = std::iter::successors(scan.outer(i), |&i| scan.outer(i));
    let Some(open) = around.take(MAX_DEPTH).last() else {
        return About::File;
    };
    let head = (0..open).rev().take(MAX_HEAD);
    let head = head.take_while(|&i| !(scan.is_first(i) && scan.code(i) == "}"));
    let Some(at) = head.into_iter().find(|&i| scan.code(i) == "func") else {
        return About::File;
    };
    let name = if scan.code(at + 1) == "(" {
        scan.skip(at + 1)
    } else {
        at + 1
    };
    About::Code(format!("func {}", scan.code(name)).into())
}

fn constraints(found: &mut Collector, scan: &Scan, path: &str) {
    let mark = |line, text: &str, rule: &str| {
        Mark::new(WeakKind::TestSkipped, "build", line, text)
            .with_rule(rule)
            .about(About::File)
            .with_range(Some(WHOLE))
    };
    for comment in scan.comments.iter().take_while(|comment| comment.next == 0) {
        let text = &scan.source[comment.start..comment.end];
        let new = text.strip_prefix("//go:build ");
        let old = text.strip_prefix("//").map(str::trim_start);
        let old = old.and_then(|text| text.strip_prefix("+build "));
        if let Some(rule) = new.or(old) {
            found.mark(mark(comment.line, text, rule.trim()));
        }
    }
    let name = file_name(path).trim_end_matches("_test.go");
    if let Some((_, system)) = name.rsplit_once('_')
        && ONLY_FOR.contains(&system)
    {
        found.mark(mark(1, file_name(path), system));
    }
}

pub(super) fn is_assertion(scan: &Scan, i: usize) -> bool {
    let word = scan.code(i);
    let of_testing = matches!(
        word,
        "Error" | "Errorf" | "Fatal" | "Fatalf" | "Fail" | "FailNow"
    );
    let owner = i.checked_sub(2).map_or("", |i| scan.code(i));
    scan.before(i) == "."
        && scan.code(i + 1) == "("
        && (of_testing || matches!(owner, "assert" | "require" | "is"))
}
