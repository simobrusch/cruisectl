//! When a finding may be called sure: only if nothing speaks against it.

use super::tests::{EXIT, found, log, note, step};
use super::*;

/// The message for a script with this output, and whether it is sure.
pub(super) fn read(output: &str) -> (String, bool) {
    in_log(&(step("./x", output) + EXIT))
}

pub(super) fn in_log(text: &str) -> (String, bool) {
    let (message, finding) = found(text).unwrap_or_else(|| panic!("nothing found: {text}"));
    (message, finding.is_sure)
}

pub(super) fn action(output: &str) -> String {
    format!("##[group]Run shop/lint@v2\nwith:\n  all: true\n##[endgroup]\n{output}\n")
}

pub(super) fn sure(text: &str) -> (String, bool) {
    (text.into(), true)
}

pub(super) fn unsure(text: &str) -> (String, bool) {
    (text.into(), false)
}

#[test]
fn one_failed_step_with_one_clear_error_is_sure() {
    for (output, message) in [
        (
            "error[E1]: a\n\nerror[E2]: b\nerror: could not compile `shop`",
            "error[E1]: a",
        ),
        (
            "thread 'a' panicked at src/a.rs:3:5:\nno total\n\nerror: test failed, to rerun pass `--lib`",
            "thread 'a' panicked at src/a.rs:3:5:",
        ),
        (
            "E       assert 3 == 4\n\ntests/test_a.py:8: AssertionError\n== 1 failed, 1 passed in 0.03s ==",
            "E       assert 3 == 4",
        ),
        (
            "--- FAIL: TestTotal (0.00s)\n    a_test.go:12: got 3\nFAIL\nFAIL\tshop/a\t0.003s\nFAIL",
            "--- FAIL: TestTotal (0.00s)",
        ),
        ("building\n##[error]no such shop\nbye", "no such shop"),
        (
            "checking\nfatal: not a git repository",
            "fatal: not a git repository",
        ),
        (
            "error: disk full\nerror: failed to deploy: disk full",
            "error: disk full",
        ),
    ] {
        assert_eq!(read(output), sure(message), "{output}");
    }
    let failed = action("##[error]no such shop");
    assert_eq!(in_log(&failed), sure("no such shop"));
}

#[test]
fn a_second_failed_step_makes_it_unsure() {
    let first = action("##[error]bad style");
    let second = action("##[error]no such shop");
    assert_eq!(in_log(&(first.clone() + &second)), unsure("bad style"));
    let cancelled = step("./x", "waiting") + "##[error]The operation was canceled.\n";
    assert_eq!(in_log(&(first + &cancelled)), unsure("bad style"));
    let allowed = step("./a", "error[E1]: a") + EXIT;
    assert_eq!(in_log(&(allowed + &cancelled)), unsure("error[E1]: a"));
}

#[test]
fn a_step_that_nothing_calls_failed_is_unsure() {
    let passed = step("./x", "##[error]noted, but went on\nall fine");
    assert_eq!(in_log(&passed), unsure("noted, but went on"));
    // Nobody knows what kind of step this was.
    assert_eq!(in_log("##[error]noted\n"), unsure("noted"));
    let cancelled = step("./x", "##[error]noted") + "##[error]The operation was canceled.\n";
    assert_eq!(in_log(&cancelled), unsure("noted"));
}

#[test]
fn a_step_that_ran_out_of_time_failed_for_that() {
    let end = "The action 'Test' has timed out after 5 minutes.";
    let slow = step("npm test", "##[error]noted\nerror[E1]: caught") + "##[error]" + end;
    assert_eq!(in_log(&slow), sure(end));
}

#[test]
fn a_contradiction_makes_it_unsure() {
    for (output, message) in [
        // Something clear that the program survived.
        (
            "panic: no price\nserver recovered\nerror: disk full",
            "panic: no price",
        ),
        (
            "panic: no price\nserver recovered\n##[error]disk full",
            "panic: no price",
        ),
        (
            "panic: no price\nserver recovered\nDeploy failed: the bucket is gone",
            "panic: no price",
        ),
        (
            "panic: no price [recovered]\n--- PASS: TestA\n--- FAIL: TestB (0.00s)",
            "panic: no price [recovered]",
        ),
        // Words of failure after an error.
        (
            "error: no cache found\nbuild ok\nDeploy failed: the bucket is gone",
            "Deploy failed: the bucket is gone",
        ),
        (
            "error: disk full\ncleaning up\nthe cache was not found",
            "the cache was not found",
        ),
        // Two errors, and nothing says which one did no harm.
        (
            "error: no cache\nbuild ok\nerror: disk full",
            "error: no cache",
        ),
        // The later one of an error and a place.
        (
            "fatal: no such tag\nchecking\na/b.go:7:1: use of `x` is forbidden\n2 issues",
            "a/b.go:7:1: use of `x` is forbidden",
        ),
        (
            "server.go:10:2: listening on 80\nerror: port taken",
            "error: port taken",
        ),
        // It only says how a command ended, so the reason stands elsewhere.
        (
            "no openssl\nError: building at \"RUN bundle\": while running: exit status 5",
            "Error: building at \"RUN bundle\": while running: exit status 5",
        ),
        // Guesses.
        ("a.go:1:2: listening on 80", "a.go:1:2: listening on 80"),
        ("access denied", "access denied"),
        ("Tests failed", "Tests failed"),
        (
            "##[error]Attempt 1 failed, retrying",
            "Attempt 1 failed, retrying",
        ),
        ("error: no cache\n1\n2\n3\n4\n5\n6\n7\n8", "error: no cache"),
    ] {
        assert_eq!(read(output), unsure(message), "{output}");
    }
}

#[test]
fn without_a_log_only_a_single_annotation_is_sure() {
    let exit = note("Process completed with exit code 1.");
    let is_sure = |notes: &[Annotation]| first_error(notes, None).expect("a finding").is_sure;
    assert!(is_sure(&[note("no such shop")]));
    let warning = Annotation {
        level: Level::Warning,
        ..note("old")
    };
    assert!(is_sure(&[warning, note("no such shop")]));
    // It can come from an action that passed.
    assert!(!is_sure(&[exit, note("bad style")]));
    assert!(!is_sure(&[note("no such shop"), note("bad style")]));
    for vague in [
        "error: test failed, to rerun",
        "deploy: no shop, exit status 3",
        "Attempt 1 failed, retrying",
    ] {
        assert!(!is_sure(&[note(vague)]), "{vague}");
    }
}

#[test]
fn an_annotation_stands_only_where_github_marked_all_of_it() {
    let read = |message: &str, output: &str| {
        let log = log(&(step("./x", output) + EXIT));
        let finding = first_error(&[note(message)], Some(&log)).expect("a finding");
        (finding.from == Source::Annotation, finding.is_sure)
    };
    assert_eq!(read("no price", "##[error]no price"), (true, true));
    assert_eq!(
        read("no price", "##[error]a.c:1: no price (E1)"),
        (true, true)
    );
    // Not marked, or only a part of a word.
    assert_eq!(read("no price", "no price"), (true, false));
    assert_eq!(read("no price", "no price\nfatal: no shop"), (false, true));
    assert_eq!(read("rice", "##[error]no price"), (false, true));
    assert_eq!(read("no pri", "##[error]no price"), (false, true));
    // Something clear stands before it.
    let output = "error[E1]: a\n##[error]no price";
    assert_eq!(read("no price", output), (true, false));
}

#[test]
fn in_docker_only_the_failed_part_counts() {
    let failed = "ERROR: process \"/bin/sh -c lint\" did not complete successfully: exit code: 1";
    let output = format!(
        "#1 [internal] load git source\n#1 0.016 fatal: Not a valid object name 57fb6b6\n#1 DONE 1s\n\
         #23 [lint 1/1] RUN lint\n#23 113.4 a/b.go:78:18: use of `x` is forbidden\n#23 113.4 2 issues:\n\
         #24 error: stopped\n#23 {failed}\n------\n > [lint 1/1] RUN lint:\n\
         113.4 a/b.go:78:18: use of `x` is forbidden\n------\n{failed}"
    );
    let expected = "#23 113.4 a/b.go:78:18: use of `x` is forbidden";
    assert_eq!(read(&output), unsure(expected));
    let missing = "#3 ERROR: node:99-slim: not found\n------\nDockerfile:1\n\
        ERROR: failed to build: failed to solve: node:99-slim: not found";
    assert_eq!(read(missing), unsure("#3 ERROR: node:99-slim: not found"));
    // This build was allowed to fail.
    let later = format!("{missing}\nerror: disk full");
    assert_eq!(read(&later), unsure("#3 ERROR: node:99-slim: not found"));
    let marked = format!("{missing}\n##[error]failed to solve: node:99-slim: not found");
    assert_eq!(
        read(&marked),
        sure("failed to solve: node:99-slim: not found")
    );
    // A part that only gives its exit code explains nothing.
    let silent = format!("#1 0.1 fatal: no tag\n#2 {failed}");
    assert_eq!(read(&silent), unsure("#1 0.1 fatal: no tag"));
}

#[test]
fn counts_are_no_reason() {
    let output = " FAIL  serve web/a.spec.ts > accepts\nError: Timeout waiting for the page\n \
        ❯ Timeout._onTimeout web/a.spec.ts:1099:9\n\n\n Test Files  1 failed | 98 passed (119)\n      \
        Tests  1 failed | 1343 passed (1549)\n   Start at  17:37:03\n   Duration  43.85s";
    let (message, finding) = found(&(step("npm test", output) + EXIT)).expect("a finding");
    assert_eq!(message, "Error: Timeout waiting for the page");
    let place = finding.place.expect("a place");
    assert_eq!(
        (place.path.as_str(), place.line),
        ("web/a.spec.ts", Some(1099))
    );
    for counts in [
        "Tests run: 5, Failures: 1, Errors: 0",
        "21 tests completed, 1 failed",
    ] {
        let output = format!("KeyError: 'a'\n{counts}");
        assert_eq!(read(&output), unsure("KeyError: 'a'"), "{counts}");
    }
}

#[test]
fn only_a_try_that_was_repeated_is_left_out() {
    for text in [
        "upload failed after 5 attempts",
        "error: login attempts exceeded",
        "error: attempt to divide by zero",
    ] {
        assert_eq!(read(text).0, text);
    }
    let last = "Final attempt failed. Child_process exited with error code 1";
    assert_eq!(read(&format!("##[error]{last}")).0, last);
    let output = "error: attempt 2 failed\nerror: no answer, trying again\nerror: disk full";
    assert_eq!(read(output), sure("error: disk full"));
}

#[test]
fn a_place_above_the_message_must_belong_to_it() {
    for (output, place) in [
        ("src/a.ts:3:1 checked\nerror: disk full", None),
        ("  File \"a.py\", line 3, in b\nKeyError: 'c'", Some("a.py")),
    ] {
        let (_, finding) = found(&(step("./x", output) + EXIT)).expect("a finding");
        assert_eq!(finding.place.map(|found| found.path).as_deref(), place);
    }
}

/// GitHub marks the second line of an error of Rust.
#[test]
fn a_marked_place_is_not_the_message() {
    let output = "error: this looks like `matches!`\n##[error]   --> src/a.rs:4:5\n    |\n";
    let (message, finding) = found(&(step("cargo clippy", output) + EXIT)).expect("a finding");
    assert_eq!(message, "error: this looks like `matches!`");
    assert_eq!(finding.place.expect("a place").line, Some(4));
}
