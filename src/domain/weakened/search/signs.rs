//! Which words check something in a test, end it, or skip it.

use super::super::helpers::sounds_like_check;
use super::super::scan::{Scan, Tongue};
use super::super::{go, java, python, rust, script};

/// What a word does to the test around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sign {
    Checks,
    Fails,
    /// The test ends here, and nothing shows that it did.
    Leaves,
    /// The runs show that it is skipped.
    Skips,
    None,
}

/// Functions of the usual tools that call what they are given, before they come back or
/// before the test ends.
const RUNNERS: [&str; 16] = [
    "Cleanup",
    "Fuzz",
    "Run",
    "act",
    "allow_duplicates",
    "block_on",
    "each",
    "forEach",
    "for_each",
    "in_scope",
    "runInAction",
    "step",
    "test",
    "untilAsserted",
    "waitFor",
    "with_settings",
];

/// Whether a function that something is given surely calls it.
pub(super) fn is_runner(scan: &Scan, first: &str, last: &str, is_awaited: bool) -> bool {
    match last {
        // Rust and Java only do that once somebody asks for the values.
        "map" | "flatMap" => scan.tongue() == Tongue::Script,
        "then" | "finally" if scan.tongue() == Tongue::Script => is_awaited || first == "cy",
        // Cypress waits for all of its commands.
        "should" | "within" | "and" => first == "cy",
        _ => RUNNERS.contains(&last),
    }
}

/// Whether some calls of a test say themselves how many checks it needs, so that it
/// fails if some are left out: `expect.assertions(1)`.
pub(super) fn counts_checks(scan: &Scan, i: usize) -> bool {
    let call = [i, i + 1, i + 2, i + 3].map(|i| scan.code(i));
    let is_known = matches!(
        call,
        ["expect", ".", "assertions" | "hasAssertions", "("] | ["t", ".", "plan", "("]
    );
    scan.tongue() == Tongue::Script && is_known && scan.code(i + 4) != "0"
}

pub(super) fn sign(scan: &Scan, i: usize) -> Sign {
    if !scan.is_word(i) {
        return Sign::None;
    }
    if is_skip(scan, i) {
        Sign::Skips
    } else if is_failure(scan, i) {
        Sign::Fails
    } else if leaves(scan, i) {
        Sign::Leaves
    } else if is_check(scan, i) {
        Sign::Checks
    } else {
        Sign::None
    }
}

fn owner<'a>(scan: &Scan<'a>, i: usize) -> &'a str {
    if scan.before(i) == "." {
        i.checked_sub(2).map_or("", |i| scan.code(i))
    } else {
        ""
    }
}

fn is_skip(scan: &Scan, i: usize) -> bool {
    let word = scan.code(i);
    let is_word = matches!(
        word,
        "Skip"
            | "SkipNow"
            | "Skipf"
            | "SkipTest"
            | "abort"
            | "fixme"
            | "pending"
            | "skip"
            | "skipTest"
            | "xfail"
    );
    let is_error = matches!(word, "raise" | "throw") && {
        let named = (i + 1..i + 5).map(|i| scan.code(i));
        let mut named = named.take_while(|word| *word != "(");
        named.any(|word| {
            let starts = ["Skip", "TestAborted", "AssumptionViolated"];
            starts.iter().any(|start| word.starts_with(start))
        })
    };
    is_word && scan.code(i + 1) == "(" || is_error
}

fn is_failure(scan: &Scan, i: usize) -> bool {
    let word = scan.code(i);
    let is_call = scan.code(i + 1) == "(";
    let has_reason = is_call && scan.partner(i + 1) != Some(i + 2);
    match scan.tongue() {
        Tongue::Rust => {
            let is_macro = scan.code(i + 1) == "!";
            let is_panic = matches!(word, "panic" | "unreachable" | "todo" | "unimplemented");
            let is_false = word == "assert" && scan.code(i + 3) == "false";
            is_macro && (is_panic || is_false)
                || word == "Err" && is_call && matches!(scan.before(i), "return" | ";" | "{" | "}")
        }
        Tongue::Go => match word {
            "Fatal" | "Fatalf" | "Error" | "Errorf" => has_reason && scan.before(i) == ".",
            "Fail" | "FailNow" => is_call && scan.before(i) == ".",
            "panic" => is_call,
            _ => false,
        },
        Tongue::Script => match word {
            "throw" => true,
            "fail" | "unreachable" => {
                is_call && matches!(owner(scan, i), "" | "assert" | "expect" | "t" | "done")
            }
            "reject" | "done" => has_reason && scan.before(i) != ".",
            _ => false,
        },
        Tongue::Python => match word {
            "raise" => true,
            "fail" => is_call && matches!(owner(scan, i), "self" | "pytest"),
            "assert" => scan.code(i + 1) == "False",
            _ => false,
        },
        Tongue::Java => match word {
            "throw" => true,
            "fail" => is_call,
            _ => false,
        },
    }
}

fn leaves(scan: &Scan, i: usize) -> bool {
    let word = scan.code(i);
    let owner = owner(scan, i);
    if word == "return" {
        return true;
    }
    if scan.code(i + 1) != "(" {
        return false;
    }
    match scan.tongue() {
        Tongue::Rust => word == "exit" && scan.before(i) != ".",
        Tongue::Go => matches!((owner, word), ("os", "Exit") | (_, "Goexit")),
        Tongue::Script => word == "exit" && owner == "process",
        Tongue::Python => match word {
            "exit" => matches!(owner, "" | "sys"),
            "_exit" | "quit" => true,
            _ => false,
        },
        Tongue::Java => matches!((owner, word), ("System", "exit") | (_, "halt")),
    }
}

fn is_check(scan: &Scan, i: usize) -> bool {
    let is_known = match scan.tongue() {
        Tongue::Rust => rust::is_assertion(scan, i),
        // `err.Error()` only gives back a text.
        Tongue::Go => go::is_assertion(scan, i) && !scan.code(i).starts_with("Error"),
        Tongue::Script => {
            script::is_assertion(scan, i) || scan.code(i) == "should" && scan.code(i + 1) == "("
        }
        Tongue::Python => python::is_assertion(scan, i),
        Tongue::Java => java::is_assertion(scan, i),
    };
    is_known || sounds_like_check(scan, i)
}

/// Whether a `catch` with this head also takes a failed check.
pub(super) fn catches_checks(scan: &Scan, (from, to): (usize, usize)) -> bool {
    let mut words = (from..to).map(|i| scan.code(i));
    match scan.tongue() {
        Tongue::Python => {
            from == to || {
                let broad = ["Exception", "BaseException", "AssertionError"];
                words.any(|word| broad.contains(&word))
            }
        }
        Tongue::Java => words.any(|word| {
            word == "Throwable" || word == "Error" || word.starts_with("AssertionFailed") || {
                word == "AssertionError"
            }
        }),
        _ => true,
    }
}
