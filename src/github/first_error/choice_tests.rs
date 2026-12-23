//! Which of several candidates is the reason.

use super::tests::{EXIT, found, log, note, step};
use super::*;

fn message(output: &str) -> Option<String> {
    found(&(step("./x", output) + EXIT)).map(|(message, _)| message)
}

#[test]
fn an_error_that_did_no_harm_loses() {
    for (output, expected) in [
        (
            "error: no cache found, building from scratch\nbuild ok\nuploading\n\
             Deploy failed: the bucket is gone",
            "Deploy failed: the bucket is gone",
        ),
        (
            "error: attempt 1 failed, retrying\nloading\ndownload ok\n\
             Tests failed: totals differ",
            "Tests failed: totals differ",
        ),
        (
            "fatal: No names found, cannot describe anything.\nversion 0.0.0\npushing\n\
             Unable to reach registry: permission denied",
            "Unable to reach registry: permission denied",
        ),
        (
            "server.go:10:2: listening on 80\nerror: port taken",
            "error: port taken",
        ),
        (
            "ok expects \"a.c:1:2: error: bad\" to be reported\nerror: coverage 70 below 80",
            "error: coverage 70 below 80",
        ),
        (
            "a.cpp:5:10:   required from here\nb.h:3:5: error: no match",
            "b.h:3:5: error: no match",
        ),
        (
            "cannot open the cache\nerror: disk full",
            "error: disk full",
        ),
        (
            "error: attempt to divide by zero",
            "error: attempt to divide by zero",
        ),
    ] {
        assert_eq!(message(output).as_deref(), Some(expected), "{output}");
    }
    assert_eq!(message("error: attempt 3 failed, retrying"), None);
    assert_eq!(
        message("error: no server\nerror: trying again"),
        Some("error: no server".into())
    );
}

#[test]
fn python_unittest() {
    let output = |head: &str, message: &str, sum: &str| {
        format!(
            "======\n{head}: test_total (tests.test_cart.CartTest.test_total)\n------\n\
             Traceback (most recent call last):\n  File \"tests/test_cart.py\", line 8, in test_total\n    \
             total()\n{message}\n\n------\nRan 1 test in 0.001s\n\nFAILED ({sum}=1)"
        )
    };
    let error = output("ERROR", "KeyError: 'a'", "errors");
    assert_eq!(message(&error).as_deref(), Some("KeyError: 'a'"));
    let failure = output("FAIL", "AssertionError: 3 != 4", "failures");
    let expected = Some("AssertionError: 3 != 4".to_string());
    assert_eq!(message(&failure), expected);
}

#[test]
fn a_repeated_exit_code_is_no_reason() {
    for sentence in [
        "The process '/usr/bin/git' failed with exit code 128",
        "Error: Command failed with exit code 1: npm test",
        "make: *** [Makefile:2: deploy] Error 7",
        "error: Recipe `test` failed on line 3 with exit code 101",
        "ERROR: failed to solve: process \"/bin/sh -c x\" did not complete successfully: exit code: 1",
        "npm error code ELIFECYCLE",
        "npm error Lifecycle script `build` failed with error:\nnpm error code 2\nnpm error path /x",
        "[ELIFECYCLE] Command failed with exit code 1.",
        "exit status 1",
    ] {
        assert_eq!(message(sentence), None, "{sentence}");
        let marked = format!("##[error]{sentence}");
        assert_eq!(message(&marked), None, "{sentence}");
        assert_eq!(first_error(&[note(sentence)], None), None, "{sentence}");
    }
    for sentence in [
        "error: bucket missing, exit status 3",
        "error: Deploy failed with exit code 3: bucket missing",
        "error: expected exit code 0, got 1",
        "error: the exit code is missing",
        "make: *** No rule to make target 'x'.  Stop.",
    ] {
        assert_eq!(message(sentence).as_deref(), Some(sentence));
    }
    // The action failed, although its own words don't say why.
    let action = "##[group]Run actions/checkout@v6\n##[endgroup]\nfatal: no such branch\n\
        ##[error]The process '/usr/bin/git' failed with exit code 128\n";
    let (message, _) = found(action).expect("a finding");
    assert_eq!(message, "fatal: no such branch");
}

#[test]
fn a_summary_wins_only_alone() {
    let notes = [
        note("the price is missing"),
        note("error: test failed, to rerun pass `--lib`"),
    ];
    let finding = first_error(&notes, None).expect("a finding");
    assert_eq!(finding.text, ["the price is missing"]);
    let summary = first_error(&notes[1..], None).expect("a finding");
    assert_eq!(summary.text, ["error: test failed, to rerun pass `--lib`"]);

    let output = "error[E1]: real\nerror: test failed, to rerun pass `--lib`";
    let log = log(&(step("cargo test", output) + EXIT));
    let finding = first_error(&notes[1..], Some(&log)).expect("a finding");
    assert_eq!(finding.from, Source::Log(6));
    let gotestsum = "=== FAIL: shop/cart TestTotal (0.00s)\n    cart_test.go:12: got 3";
    assert_eq!(
        message(gotestsum).as_deref(),
        Some("=== FAIL: shop/cart TestTotal (0.00s)")
    );
}

#[test]
fn an_annotation_must_stand_in_the_failed_step() {
    let allowed = step("./lint.sh", "##[error]bad style");
    let failed = step("cargo test", "##[error]second\n##[error]first?") + EXIT;
    let log = log(&(allowed + &failed));
    let notes = [note("first?"), note("second"), note("bad style")];
    let finding = first_error(&notes, Some(&log)).expect("a finding");
    assert_eq!(
        (finding.text, finding.is_sure),
        (vec!["second".into()], true)
    );
    let finding = first_error(&notes[2..], Some(&log)).expect("a finding");
    assert_eq!(finding.from, Source::Log(13), "{finding:?}");
}

#[test]
fn an_annotation_that_the_log_lacks_is_not_sure() {
    let quiet = log(&(step("./x", "all fine") + "##[error]The operation was canceled."));
    let notes = [note(
        "The job has exceeded the maximum execution time of 6h0m0s",
    )];
    let finding = first_error(&notes, Some(&quiet)).expect("a finding");
    assert_eq!((finding.from, finding.is_sure), (Source::Annotation, false));
    let other = step("./lint.sh", "##[error]bad style") + &step("./x", "all fine") + EXIT;
    assert_eq!(first_error(&[note("bad style")], Some(&log(&other))), None);
}

#[test]
fn several_failed_steps_make_it_unsure() {
    let first = step("./a.sh", "error[E1]: a") + EXIT;
    let second = step("./b.sh", "error[E2]: b") + EXIT;
    let (_, alone) = found(&first).expect("a finding");
    assert!(alone.is_sure);
    let (_, both) = found(&(first.clone() + &second)).expect("a finding");
    assert_eq!(
        (both.text[0].as_str(), both.is_sure),
        ("error[E1]: a", false)
    );
}

#[test]
fn an_annotation_names_only_files_of_the_repository() {
    for (path, place) in [
        ("/home/runner/work/shop/shop/src/a.rs", Some("src/a.rs")),
        ("./README", Some("README")),
        ("/etc/passwd", None),
        ("../other/a.rs", None),
        ("node_modules/a/b.js", None),
        ("https://shop.test/a.rs", None),
        (".github", None),
        ("", None),
    ] {
        let note = Annotation {
            path: path.into(),
            ..note("bad")
        };
        let found = first_error(&[note], None).expect("a finding").place;
        assert_eq!(found.map(|found| found.path).as_deref(), place, "{path}");
    }
}
