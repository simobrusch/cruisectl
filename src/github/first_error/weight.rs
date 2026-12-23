//! Judges how much a single line of a log says about the failure.

use super::closing::{after_npm, is_end, is_only_exit, starts, without_error};
use super::place::is_source;
use crate::domain::{LineKind, LogLine};

/// The words of a tally, apart from its numbers.
const TALLY: &[&str] = &[
    "and",
    "completed",
    "deselected",
    "errors",
    "failed",
    "failures",
    "files",
    "filtered",
    "finished",
    "ignored",
    "in",
    "leaky",
    "measured",
    "out",
    "passed",
    "pending",
    "result",
    "run",
    "skipped",
    "slow",
    "suites",
    "summary",
    "test",
    "tests",
    "todo",
    "total",
    "warnings",
    "xfailed",
    "xpassed",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Weight {
    /// The form in which a compiler or a test names an error, or one that
    /// GitHub marked.
    Exact,
    /// Calls itself an error. It can also be one that did no harm.
    Likely,
    /// Names a place in a file. Compilers write errors like this, but programs
    /// also write what they do.
    Possible,
    /// Only names what failed, not why.
    Summary,
    /// Has words of failure. Counts only at the very end.
    Hint,
}

/// `None` if the line says nothing about a failure.
pub(super) fn weight(line: &LogLine) -> Option<Weight> {
    let text = without_frame(&line.text);
    if is_warning(line) || is_end(text) || text.is_empty() {
        return None;
    }
    let is_marked = line.kind == LineKind::Error;
    if is_exact(text) {
        Some(Weight::Exact)
    } else if is_only_exit(text)
        || (!is_marked && (failures(text) == Some(false) || is_retry(text)))
    {
        None
    } else if is_summary(text) || (is_marked && text.starts_with("--> ")) {
        Some(Weight::Summary)
    } else if is_marked {
        Some(Weight::Exact)
    } else if is_likely(text) {
        Some(Weight::Likely)
    } else if is_at_column(text) || text.contains(": error: ") {
        Some(Weight::Possible)
    } else {
        is_hint(text).then_some(Weight::Hint)
    }
}

/// Whether the line is no output of its own, or calls itself a warning or less.
pub(super) fn is_warning(line: &LogLine) -> bool {
    let text = without_frame(&line.text);
    let mild = ["warn", "[warn", "[info", "npm warn"];
    match line.kind {
        LineKind::Plain => mild.iter().any(|start| starts(text, start)),
        LineKind::Error => false,
        _ => true,
    }
}

/// Without what tools put before every line: `#9 1.204 ` of Docker, `│ ` of
/// Terraform, and signs.
pub(super) fn without_frame(text: &str) -> &str {
    let text = without_docker(text.trim());
    text.trim_start_matches(['│', '✘', '✖', '×', '❌', ' '])
}

fn without_docker(text: &str) -> &str {
    let after_number = |text: &'_ str| {
        let end = text.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        (end > 0 && text[end..].starts_with(' ')).then_some(end + 1)
    };
    let Some(rest) = text.strip_prefix('#') else {
        return text;
    };
    let Some(rest) = after_number(rest).map(|end| &rest[end..]) else {
        return text;
    };
    after_number(rest).map_or(rest, |end| &rest[end..])
}

/// The message without what stands before it, to compare it with others.
pub(super) fn message(text: &str) -> &str {
    without_error(without_frame(text))
}

fn is_exact(text: &str) -> bool {
    form(text).is_some_and(|form| form != Form::Place)
}

/// The forms in which tools write an error. Lines of the same form come from
/// the same tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Rust,
    RustFormat,
    Go,
    Gradle,
    /// What a program can also catch and survive.
    Crash,
    Compiler,
    TypeScript,
    /// `3:5  error  ...`
    Column,
    Pytest,
    TestFile,
    Tap,
    /// Only a place and a message, see [`Weight::Possible`].
    Place,
}

type Check = fn(&str) -> bool;

pub(super) fn form(text: &str) -> Option<Form> {
    let text = without_frame(text);
    let starting = [
        ("error[", Form::Rust),
        ("Diff in ", Form::RustFormat),
        ("--- FAIL:", Form::Go),
        ("=== FAIL: ", Form::Go),
        ("* What went wrong:", Form::Gradle),
        ("AssertionError", Form::Crash),
        ("panic: ", Form::Crash),
        ("fatal error: ", Form::Crash),
        ("error TS", Form::TypeScript),
    ];
    let start = starting.iter().find(|(start, _)| text.starts_with(start));
    let checks: [(Check, Form); 8] = [
        (is_panic, Form::Crash),
        (is_compiler, Form::Compiler),
        (is_typescript, Form::TypeScript),
        (is_column, Form::Column),
        (is_pytest, Form::Pytest),
        (is_failed_file, Form::TestFile),
        (is_failed_tap, Form::Tap),
        (is_at_column, Form::Place),
    ];
    let check = || checks.iter().find(|(is_form, _)| is_form(text));
    start
        .map(|(_, form)| *form)
        .or_else(|| check().map(|(_, form)| *form))
}

fn is_panic(text: &str) -> bool {
    text.starts_with("thread ") && text.contains(" panicked at ")
}

/// `a.c:4:5: error: ...`
fn is_compiler(text: &str) -> bool {
    has_place_before(text, &[": error: ", ": fatal error: "])
}

/// `src/cart.ts(12,5): error TS2322: ...`
fn is_typescript(text: &str) -> bool {
    has_place_before(text, &[": error TS", " - error TS"])
}

/// A test can quote such a line, so the place must come first.
fn has_place_before(text: &str, marks: &[&str]) -> bool {
    let mut places = marks.iter().filter_map(|mark| text.split_once(mark));
    places.any(|(place, _)| !place.contains(char::is_whitespace))
}

/// `3:5  error  'x' is not defined`
fn is_column(text: &str) -> bool {
    let (place, rest) = text.split_once(' ').unwrap_or_default();
    let (line, column) = place.split_once(':').unwrap_or_default();
    let is_place = line.parse::<u32>().is_ok() && column.parse::<u32>().is_ok();
    is_place && rest.trim_start().starts_with("error ")
}

/// `E       assert 3 == 4`, or a test in pytest's list at the end.
fn is_pytest(text: &str) -> bool {
    let rest = text.strip_prefix("E   ");
    let is_error = rest.is_some_and(|rest| !rest.trim().is_empty());
    is_error || (text.starts_with("FAILED ") && !text.starts_with("FAILED ("))
}

/// `FAIL src/cart.test.js`, but not the package that Go names at the end.
fn is_failed_file(text: &str) -> bool {
    let name = text.strip_prefix("FAIL ").unwrap_or_default();
    let name = name.strip_prefix(' ').unwrap_or(name);
    is_source(name.split(' ').next().unwrap_or_default())
}

/// `not ok 3 - adds`, unless it was expected to fail.
fn is_failed_tap(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.starts_with("not ok ") && !lower.contains("# todo") && !lower.contains("# skip")
}

/// `cart.go:10:2: undefined: price`
fn is_at_column(text: &str) -> bool {
    let (place, message) = text.split_once(": ").unwrap_or_default();
    let mut parts = place.rsplitn(3, ':');
    let is_number = |part: Option<&str>| part.is_some_and(|part| part.parse::<u32>().is_ok());
    let has_numbers = is_number(parts.next()) && is_number(parts.next());
    let message = message.trim_start();
    let mild = ["warning", "note", "info", "required from"];
    has_numbers
        && parts.next().is_some_and(is_source)
        && !mild.iter().any(|word| starts(message, word))
}

/// An error that was followed by another try.
pub(super) fn is_retry(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let words: Vec<&str> = words(&lower).collect();
    let is_try =
        |words: &[&str]| words[0] == "attempt" && is_number(words[1]) && words[2] == "failed";
    lower.contains("retrying") || lower.contains("trying again") || words.windows(3).any(is_try)
}

/// Whether something failed, by a tally such as `Tests  1 failed | 98 passed`
/// or `Failures: 1`. `None` if the line is none.
fn failures(text: &str) -> Option<bool> {
    let lower = text.to_ascii_lowercase();
    let is_border = |c: char| c.is_whitespace() || "|,;()[]=".contains(c);
    let words = lower
        .split(is_border)
        .map(|word| word.trim_end_matches(['.', ':']));
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    let count = |pair: &[&str]| match (pair[0], pair[1]) {
        (number, "failed") | ("failures", number) if is_number(number) => Some(number != "0"),
        (number, "passed") if is_number(number) => Some(false),
        _ => None,
    };
    let is_tally = words
        .iter()
        .all(|word| TALLY.contains(word) || is_amount(word));
    let counts = words.windows(2).filter_map(count);
    is_tally.then(|| counts.max()).flatten()
}

/// `12`, `0.03s` or `0:22:16`, but no address.
fn is_amount(word: &str) -> bool {
    let number = word.trim_end_matches(['m', 's', '%']);
    let is_number = number
        .bytes()
        .all(|byte| byte.is_ascii_digit() || b".:".contains(&byte));
    is_number && number.starts_with(|c: char| c.is_ascii_digit()) && number.matches('.').count() < 2
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    let words = text.split(|c: char| !c.is_alphanumeric());
    words.filter(|word| !word.is_empty())
}

fn is_number(word: &str) -> bool {
    word.bytes().all(|byte| byte.is_ascii_digit())
}

pub(super) fn is_summary(text: &str) -> bool {
    let starting = [
        "error: could not compile",
        "error: test failed",
        "error: test run failed",
        "error: aborting due to",
        "test result: failed",
        "traceback (most recent call last)",
        "fail: ",
        "failed (",
    ];
    starting.iter().any(|part| starts(text, part))
        || text.ends_with(" ... FAILED")
        || text == "FAIL"
        || text.starts_with("FAIL ")
        || is_unittest(text)
        || is_headline(text)
        || failures(text).is_some()
        || after_npm(text).is_some_and(|rest| !is_npm_reason(rest))
}

/// `BUILD FAILED` or `Tests failed.`
fn is_headline(text: &str) -> bool {
    let lower = text.trim_end_matches(['.', '!']).to_ascii_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    let is_word = |word: &&str| word.chars().all(char::is_alphabetic);
    let is_failed = words
        .last()
        .is_some_and(|last| matches!(*last, "failed" | "failure"));
    words.len() <= 3 && is_failed && words.iter().all(is_word)
}

/// `ERROR: test_total (tests.test_cart.CartTest.test_total)` of Python. The
/// reason stands below.
fn is_unittest(text: &str) -> bool {
    let name = text
        .strip_prefix("ERROR: ")
        .and_then(|rest| rest.split_once(" ("));
    name.is_some_and(|(name, _)| !name.contains(' '))
}

/// npm explains its own errors under a code such as `E404`.
fn is_npm_reason(rest: &str) -> bool {
    rest.starts_with("code E") || starts(rest, "missing script")
}

fn is_likely(text: &str) -> bool {
    let starting = [
        "error: ",
        "[error] ",
        "fatal: ",
        "npm err",
        "exception in thread",
    ];
    starting.iter().any(|part| starts(text, part))
        || text.starts_with("ERROR ")
        || (text.starts_with("make") && text.contains(": *** "))
        || is_exception(text)
}

/// `KeyError: 'url'`, `java.lang.IllegalStateException: closed` or
/// `Error [ERR_REQUIRE_ESM]: ...`
fn is_exception(text: &str) -> bool {
    let text = text.strip_prefix("Uncaught ").unwrap_or(text);
    let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_');
    let rest = text.trim_start_matches(is_name);
    let name = &text[..text.len() - rest.len()];
    let is_error = name.ends_with("Error") || name.ends_with("Exception");
    is_error && (rest.starts_with(": ") || rest.starts_with(" ["))
}

fn is_hint(text: &str) -> bool {
    let words = [
        "failed",
        "failure",
        "cannot ",
        "can't ",
        "could not ",
        "unable to ",
        "not found",
        "no such file",
        "denied",
        "refused",
        "timed out",
        "unbound variable",
        "syntax error",
        "curl: (",
    ];
    let lower = text.to_ascii_lowercase();
    !lower.contains("no fail") && words.iter().any(|word| lower.contains(word))
}
