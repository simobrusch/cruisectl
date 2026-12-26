//! What is sure about a test, and what nobody can tell. Only code that a runner surely
//! takes for a test counts as one, and whatever isn't known here is a doubt.

use super::super::search::{Budget, tests_named};
use super::*;

mod early;
mod forms;
mod go;
mod java;
mod known;
mod loops;
mod more;
mod near;
mod never;
mod odd;
mod python;
mod rust;
mod script;
mod unclear;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Say {
    Runs,
    Skipped,
    Unsure,
    Nothing,
}

use Say::{Nothing, Runs, Skipped, Unsure};

fn say(path: &str, source: &str, name: &str) -> Say {
    // Without it, nobody knows whose checks these are.
    let is_bare = path.contains(".java") && !source.contains("import ");
    let import = "import static org.junit.jupiter.api.Assertions.*; ";
    let text = Text::Whole(format!("{}{source}", if is_bare { import } else { "" }));
    let named = tests_named(path, &text, &[name], true, &mut Budget::default());
    match (named.found.as_slice(), named.unsure.as_slice()) {
        ([], []) => Nothing,
        ([], [doubt]) => {
            assert_eq!(doubt.name, name);
            assert!(!doubt.why.is_empty(), "{source}");
            Unsure
        }
        ([test], []) if test.is_skipped => Skipped,
        ([_], []) => Runs,
        _ => panic!("{named:?} in {source}"),
    }
}

/// All sources in which a name has the wrong answer, so one run shows them all.
fn check(path: &str, name: &str, cases: &[(Say, &str)]) {
    let wrong: Vec<String> = cases
        .iter()
        .map(|(expected, source)| (expected, say(path, source, name), source))
        .filter(|(expected, said, _)| **expected != *said)
        .map(|(expected, said, source)| format!("{expected:?}, not {said:?}: {source}"))
        .collect();
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n\n"));
}

/// The same for sources that a test has put together.
fn check_made(path: &str, name: &str, cases: &[(Say, String)]) {
    let cases = cases.iter().map(|(say, source)| (*say, source.as_str()));
    check(path, name, &cases.collect::<Vec<_>>());
}
