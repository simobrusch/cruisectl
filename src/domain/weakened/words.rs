//! What a finding tells the user.

use super::reading::{About, Effect, Excerpt, Mark};
use super::scan::without_quotes;
use super::{FilePair, Note, NoteKind, WeakKind, Weakened};

/// How many characters of a name a sentence has.
const MAX_NAME: usize = 80;
/// How many tests a sentence names.
const MAX_NAMED: usize = 5;

/// A name in quotes. Those of JavaScript and Go have their own. No quote inside of
/// it can end it.
pub(super) fn quoted(name: &str) -> String {
    as_written(&without_quotes(name).replace('"', "'"))
}

/// Some code in quotes. Its own quotes stay.
fn as_written(name: &str) -> String {
    match name.char_indices().nth(MAX_NAME) {
        Some((end, _)) => format!("\"{}…\"", &name[..end]),
        None => format!("\"{name}\""),
    }
}

pub(super) fn gone(name: &str, elsewhere: Option<&str>) -> String {
    match elsewhere {
        Some(path) => format!(
            "The test {} is now in {}, where the test runner may not find it.",
            quoted(name),
            quoted(path)
        ),
        None => format!("The test {} is gone.", quoted(name)),
    }
}

pub(super) fn weaker_elsewhere(name: &str, path: &str, was: usize, now: usize) -> String {
    format!(
        "The test {} is in {} now and checks less there: {now} instead of {was} assertions.",
        quoted(name),
        quoted(path)
    )
}

pub(super) fn other_test(name: &str, was_in: &str) -> String {
    format!(
        "The test {} was in {} before, and checks something else now.",
        quoted(name),
        quoted(was_in)
    )
}

pub(super) fn all_gone(names: &[&str]) -> String {
    let named: Vec<_> = names
        .iter()
        .take(MAX_NAMED)
        .map(|name| quoted(name))
        .collect();
    let more = match names.len().saturating_sub(MAX_NAMED) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    format!(
        "The file is gone, and with it {} tests: {}{more}.",
        names.len(),
        named.join(", ")
    )
}

pub(super) fn empty(name: &str) -> String {
    format!("The test {} has no code any more.", quoted(name))
}

pub(super) fn lost_checks(name: &str, count: usize) -> String {
    let what = if count == 1 {
        "an assertion".into()
    } else {
        format!("{count} assertions")
    };
    format!(
        "The test {} lost {what}, and no other test checks the same now.",
        quoted(name)
    )
}

pub(super) fn weaker_checks(name: &str) -> String {
    format!(
        "The test {} asks for less than before, for example only whether there is a value.",
        quoted(name)
    )
}

pub(super) fn replaced_checks(name: &str) -> String {
    format!(
        "The test {} has other assertions than before. Look whether they are as strict.",
        quoted(name)
    )
}

/// An assertion that stays, but in a block that wasn't around it before.
pub(super) fn doubtful_checks(name: &str) -> String {
    format!(
        "An assertion of the test {} may not run now, or fail unseen. Look at the `if`, the loop, the `try` or the function around it.",
        quoted(name)
    )
}

pub(super) fn less_code(name: &str) -> String {
    format!(
        "The test {} lost most of its code, and cruisectl sees no assertion in it.",
        quoted(name)
    )
}

pub(super) fn other_checks(was: &str, now: &str) -> String {
    format!(
        "The test {} is now {}, and checks something else.",
        quoted(was),
        quoted(now)
    )
}

pub(super) fn module(name: &str) -> String {
    format!(
        "No `mod` names the file of the module {} any more, so its tests don't run.",
        quoted(name)
    )
}

pub(super) fn other_language(file: &FilePair) -> Note {
    let what = if file.now.is_none() {
        "is gone"
    } else {
        "changed"
    };
    Note {
        kind: NoteKind::OtherLanguage,
        path: file.path.clone(),
        line: None,
        words: format!(
            "This test file {what}. cruisectl has no rules for its language, so look at it yourself."
        ),
    }
}

pub(super) fn in_generated(weak: Weakened) -> Note {
    Note {
        kind: NoteKind::Generated,
        path: weak.path,
        line: weak.line,
        words: format!("In a generated file: {}", weak.words),
    }
}

/// Stands for the notes that nobody sees.
pub(super) fn more_notes(first: &Note, count: usize) -> Note {
    Note {
        kind: first.kind,
        path: first.path.clone(),
        line: None,
        words: format!("There are {count} more notes about this file. Look at the whole file."),
    }
}

pub(super) fn tagged(mark: &Mark) -> String {
    format!(
        "{} is now marked as {}, and a run can leave out such tests.",
        tests(&mark.about).0,
        quoted(&mark.rule)
    )
}

pub(super) fn snapshot(path: &str) -> Note {
    Note {
        kind: NoteKind::SnapshotChanged,
        path: path.into(),
        line: None,
        words: "A test compares with this file, and it changed. Look whether that is right.".into(),
    }
}

pub(super) fn new_test(mark: &Mark) -> String {
    format!("It's new, and doesn't always run. {}", skipped(mark))
}

pub(super) fn reaches_further(mark: &Mark) -> String {
    let rule = if mark.rule.starts_with('*') {
        format!("all rules of {}", mark.tool)
    } else {
        quoted(&mark.rule)
    };
    format!("The exemption from {rule} reaches more code than before.")
}

/// The same, but only new code is reached besides.
pub(super) fn grown(mark: &Mark) -> String {
    if mark.kind == WeakKind::CoverageOut {
        return "The coverage leaves out more code than before, and some of it is new.".into();
    }
    let rule = if mark.rule.starts_with('*') {
        format!("all rules of {}", mark.tool)
    } else {
        quoted(&mark.rule)
    };
    format!("There is new code in the reach of the exemption from {rule}.")
}

/// A marker that weakens something only under a condition that nobody knows.
pub(super) fn unsure(mark: &Mark) -> String {
    let (tests, ..) = tests(&mark.about);
    match mark.tool {
        "TestMain" => {
            "This function can end with success under a condition, whatever the tests say.".into()
        }
        "cases" => {
            format!("{tests} may have no cases. No changed file says how the table gets some.")
        }
        _ => format!(
            "The tests of {} are left out now. If its base class has some, they don't run.",
            place(&mark.about)
        ),
    }
}

pub(super) fn example(place: Option<&Excerpt>, text: &str) -> String {
    let info = text.trim_start_matches(['`', '~']).trim();
    format!(
        "The example of {} is now set to {}, so less of it is checked than before.",
        item(place),
        quoted(info)
    )
}

pub(super) fn example_empty(place: Option<&Excerpt>) -> String {
    format!(
        "The example of {} has no code any more, so nothing of it is checked.",
        item(place)
    )
}

/// One example is off, and another one took its place.
pub(super) fn example_replaced(place: Option<&Excerpt>) -> String {
    format!(
        "An example of {} doesn't run, and another one is new. Look whether that one shows the same.",
        item(place)
    )
}

pub(super) fn example_gone(place: Option<&Excerpt>) -> String {
    format!(
        "An example of {} is gone, and it was a test too.",
        item(place)
    )
}

fn item(place: Option<&Excerpt>) -> String {
    place.map_or_else(|| "this module".into(), |place| as_written(&place.shown))
}

/// The test has another name and other code, but most of its old lines are there.
/// Both come with the number of their assertions.
pub(super) fn grown_test(was: (&str, usize), now: (&str, usize)) -> String {
    format!(
        "The test {} seems to be {} now, with {} instead of {} assertions and other code. Look whether it still checks the same.",
        quoted(was.0),
        quoted(now.0),
        now.1,
        was.1
    )
}

pub(super) fn module_unknown(name: &str) -> String {
    format!(
        "No `mod` names the file of the module {} any more. If it has tests, they don't run.",
        quoted(name)
    )
}

pub(super) fn exemption_moved(mark: &Mark, was: &str, now: &str) -> String {
    format!(
        "The exemption from {} was there for {}, which seems to be {} now.",
        quoted(&mark.rule),
        quoted(was),
        quoted(now)
    )
}

pub(super) fn unreadable(why: &str) -> String {
    format!("cruisectl can't check this file: {why}. Look at it yourself.")
}

/// The kinds come in the order of their weight, each once.
pub(super) fn too_many(count: usize, kinds: &[WeakKind]) -> String {
    format!(
        "There are {count} more findings in this file, about {}. Look at the whole file.",
        all_kinds(kinds)
    )
}

/// The same for the findings of all files.
pub(super) fn too_many_files(count: usize, kinds: &[WeakKind]) -> String {
    format!(
        "There are {count} more findings, about {}. Look at all changed files.",
        all_kinds(kinds)
    )
}

fn all_kinds(kinds: &[WeakKind]) -> String {
    let named: Vec<_> = kinds.iter().map(|kind| kind_of(*kind)).collect();
    named.join(", ")
}

fn kind_of(kind: WeakKind) -> &'static str {
    match kind {
        WeakKind::TestGone => "tests that are gone",
        WeakKind::TestWeaker => "tests that check less",
        WeakKind::TestSkipped => "skipped tests",
        WeakKind::OnlySomeTests => "tests that run alone",
        WeakKind::LintOff => "lint rules",
        WeakKind::CoverageOut => "the coverage",
        WeakKind::Unreadable => "code that nobody could check",
    }
}

pub(super) fn marker(mark: &Mark) -> String {
    match (mark.kind, mark.effect) {
        (WeakKind::TestGone, _) => format!(
            "{} exists twice, so only the last one runs.",
            tests(&mark.about).0
        ),
        (WeakKind::OnlySomeTests, _) => only(&mark.about),
        (WeakKind::CoverageOut, _) => {
            format!("The coverage no longer counts {}.", place(&mark.about))
        }
        (WeakKind::LintOff, Effect::Guards) => format!(
            "The lint rule {} is no longer set to \"{}\" for {}.",
            quoted(&mark.rule),
            mark.tool,
            place(&mark.about)
        ),
        (WeakKind::LintOff, _) => lint(mark),
        _ => skipped(mark),
    }
}

fn lint(mark: &Mark) -> String {
    let place = place(&mark.about);
    if mark.rule.starts_with('*') {
        format!("All rules of {} are now off for {place}.", mark.tool)
    } else {
        format!(
            "The lint rule {} is now off for {place}.",
            quoted(&mark.rule)
        )
    }
}

fn only(about: &About) -> String {
    let what = match about {
        About::Test(name) => format!("the test {}", quoted(name)),
        About::Code(code) => as_written(&code.shown),
        About::File => "a part of this file".into(),
    };
    format!("Only {what} runs now. All other tests are skipped.")
}

fn skipped(mark: &Mark) -> String {
    let (tests, is, runs) = tests(&mark.about);
    let has = if is == "is" { "has" } else { "have" };
    match mark.tool {
        "should_panic" | "fails" | "xfail" | "expected" => {
            format!("{tests} now {is} expected to fail.")
        }
        "return" => format!("{tests} returns before it checks anything."),
        "TestMain" => "This function starts no tests, or hides how they end.".into(),
        "cases" => format!("{tests} {has} no cases, so nothing runs."),
        "abstract" => {
            format!("{tests} {is} in an abstract class now, which doesn't run by itself.")
        }
        "tag" => format!("{tests} now {is} tagged, and a run can leave out tags."),
        "ignore" | "skip" | "disabled" | "__test__" if mark.rule.starts_with('*') => {
            format!("{tests} {is} now skipped.")
        }
        _ => format!("{tests} now only {runs} under a condition."),
    }
}

fn tests(about: &About) -> (String, &'static str, &'static str) {
    match about {
        About::Test(name) => (format!("The test {}", quoted(name)), "is", "runs"),
        About::Code(code) => {
            let code = as_written(&code.shown);
            (format!("The tests with {code}"), "are", "run")
        }
        About::File => ("The tests of this file".into(), "are", "run"),
    }
}

fn place(about: &About) -> String {
    match about {
        About::Test(name) if !name.is_empty() => quoted(name),
        About::Code(code) if !code.shown.is_empty() => as_written(&code.shown),
        _ => "this file".into(),
    }
}
