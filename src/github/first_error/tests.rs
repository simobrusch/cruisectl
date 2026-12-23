use super::*;
use crate::domain::{FilePlace, Source};
use crate::github::log_lines;

/// The lines as GitHub delivers them, each with a time.
pub(super) fn log(text: &str) -> Vec<LogLine> {
    let raw: String = text
        .lines()
        .map(|line| format!("2026-12-22T19:51:43.6841990Z {line}\n"))
        .collect();
    log_lines(raw.as_bytes())
}

/// A step that runs `command`, as it stands in a log.
pub(super) fn step(command: &str, output: &str) -> String {
    format!(
        "##[group]Run {command}\n\u{1b}[36;1m{command}\u{1b}[0m\nshell: /usr/bin/bash -e {{0}}\n\
         env:\n  CI: true\n##[endgroup]\n{output}\n"
    )
}

pub(super) const EXIT: &str = "##[error]Process completed with exit code 1.\n";

/// The message itself, its text and its place.
pub(super) fn found(text: &str) -> Option<(String, Finding)> {
    let log = log(text);
    let finding = first_error(&[], Some(&log))?;
    let Source::Log(at) = finding.from else {
        panic!("not from the log: {finding:?}");
    };
    assert!(finding.text.contains(&log[at].text), "{finding:?}");
    Some((log[at].text.clone(), finding))
}

fn message(text: &str) -> Option<String> {
    found(text).map(|(message, _)| message)
}

pub(super) fn note(message: &str) -> Annotation {
    Annotation {
        path: ".github".into(),
        line: Some(12),
        level: Level::Failure,
        title: String::new(),
        message: message.into(),
    }
}

const FAILED_STEP: &str = "##[error]cannot find the shop\n";

#[test]
fn an_annotation_wins_over_the_log() {
    // The newest comes first.
    let notes = [
        note("Process completed with exit code 101."),
        note("a later one"),
        Annotation {
            path: "src/cart.rs".into(),
            line: Some(7),
            title: "E0308".into(),
            ..note("mismatched types\nexpected `u32`")
        },
        Annotation {
            level: Level::Warning,
            ..note("Node.js 20 is deprecated.")
        },
    ];
    let place = FilePlace {
        path: "src/cart.rs".into(),
        line: Some(7),
    };
    let expected = Finding {
        text: ["E0308", "mismatched types", "expected `u32`"]
            .map(String::from)
            .to_vec(),
        place: Some(place),
        from: Source::Annotation,
        // Several failures, and nothing says which one ended the job.
        is_sure: false,
    };
    assert_eq!(first_error(&notes, None), Some(expected.clone()));
    let output = "error[E0001]: unmarked\n##[error]mismatched types\n##[error]a later one";
    let log = log(&(step("cargo build", output) + EXIT));
    assert_eq!(first_error(&notes, Some(&log)), Some(expected));
}

#[test]
fn an_annotation_without_a_file_has_no_place() {
    let finding = first_error(&[note("No space left on device")], None).expect("a finding");
    assert_eq!(finding.text, ["No space left on device"]);
    assert_eq!(finding.place, None);
}

#[test]
fn an_annotation_is_cleaned_and_cut() {
    let long = Annotation {
        path: "a\u{1b}[31m.rs".into(),
        line: Some(0),
        title: "\u{1b}[1mbad\u{202e}".into(),
        ..note(&"line\u{7}\n".repeat(1_000))
    };
    let finding = first_error(&[long], None).expect("a finding");
    assert_eq!(finding.text.len(), 11);
    assert_eq!(finding.text[..2], ["bad", "line"]);
    assert_eq!(finding.text[10], "More lines are left out.");
    let place = finding.place.expect("a place");
    assert_eq!((place.path.as_str(), place.line), ("a.rs", None));
}

#[test]
fn the_exit_code_line_is_no_reason() {
    assert_eq!(first_error(&[], None), None);
    assert_eq!(first_error(&[], Some(&[])), None);
    let exit = [note("Process completed with exit code 1.")];
    assert_eq!(first_error(&exit, None), None);
    assert_eq!(first_error(&[note(" \u{1b}[0m ")], None), None);
    let titled = Annotation {
        title: "build".into(),
        ..exit[0].clone()
    };
    assert_eq!(first_error(&[titled], None), None);

    let only = step("make", "all fine\n") + EXIT;
    assert_eq!(first_error(&exit, Some(&log(&only))), None);
    let marked = step("make", "") + FAILED_STEP + EXIT;
    let finding = first_error(&exit, Some(&log(&marked))).expect("a finding");
    assert_eq!(finding.text, ["cannot find the shop"]);
}

#[test]
fn cancelled_jobs_are_no_cause() {
    for message in [
        "The operation was canceled.",
        "The run was canceled by @octocat.",
        "The job was canceled because \"linux\" failed.",
        "The strategy configuration was canceled because \"test.linux\" failed",
        "Canceling since a higher priority waiting request for 'ci-main' exists",
    ] {
        assert_eq!(first_error(&[note(message)], None), None, "{message}");
    }
    let cancelled =
        step("cargo test", "error: one test failed") + "##[error]The operation was canceled.\n";
    assert_eq!(message(&cancelled), None);
    // GitHub marked the error before somebody cancelled the job.
    let marked = step("lint", "##[error]unused name") + "##[error]The operation was canceled.\n";
    assert_eq!(message(&marked).as_deref(), Some("unused name"));
}

#[test]
fn running_out_of_time_is_a_cause() {
    let text = "The job has exceeded the maximum execution time of 6h0m0s";
    let notes = [note("The operation was canceled."), note(text)];
    let finding = first_error(&notes, None).expect("a finding");
    assert_eq!(finding.text, [text]);

    let slow = step("npm test", "waiting")
        + "##[error]The action 'Test' has timed out after 5 minutes.\n"
        + &step("./report.sh", "error: no report")
        + EXIT;
    let expected = "The action 'Test' has timed out after 5 minutes.";
    assert_eq!(message(&slow).as_deref(), Some(expected));
}

#[test]
fn only_the_step_that_failed_counts() {
    let log = step(
        "./probe.sh",
        "error: no cache yet\n##[error]noted, but went on",
    ) + &step("cargo build", "error[E0425]: cannot find value `total`")
        + EXIT
        + &step("./upload.sh", "error[E9999]: later")
        + EXIT;
    let expected = "error[E0425]: cannot find value `total`";
    assert_eq!(message(&log).as_deref(), Some(expected));
}

#[test]
fn an_action_fails_without_an_exit_code() {
    let log = "##[group]Run actions/checkout@v6\nwith:\n  token: ***\n##[endgroup]\n\
        ##[error]Input required and not supplied: token\n\
        Post job cleanup.\nerror: no such thing\n";
    let (message, finding) = found(log).expect("a finding");
    assert_eq!(message, "Input required and not supplied: token");
    assert_eq!(finding.text, [message]);
}

#[test]
fn the_script_itself_is_no_output() {
    let log = "##[group]Run set -e\nset -e\necho \"error: this is only the script\"\n\
        error: neither is this\nshell: /usr/bin/bash -e {0}\n##[endgroup]\nall fine\n"
        .to_string()
        + EXIT;
    assert_eq!(message(&log), None);
    // A group of the program itself doesn't start a new step.
    let own = step(
        "./all.sh",
        "error[E1]: real\n##[group]Run tests\nok\n##[endgroup]",
    ) + EXIT;
    assert_eq!(message(&own).as_deref(), Some("error[E1]: real"));
}

#[test]
fn a_warning_before_the_error_is_left_out() {
    let output = "warning: error: only a joke\n##[warning]Node 20 is old\nnpm warn EBADENGINE\n\
        error: the cart is empty\n  at line 3";
    let (_, finding) = found(&(step("./cart", output) + EXIT)).expect("a finding");
    assert_eq!(finding.text, ["error: the cart is empty", "  at line 3"]);
}

#[test]
fn a_few_lines_around_the_error_are_kept() {
    let lines: Vec<String> = (0..40).map(|n| format!("line {n}")).collect();
    let mut output = lines.clone();
    output[20] = "error: here".into();
    let (_, finding) = found(&(step("./x", &output.join("\n")) + EXIT)).expect("a finding");
    let mut expected = lines[18..28].to_vec();
    expected[2] = "error: here".into();
    assert_eq!(finding.text, expected);
}

#[test]
fn a_log_without_a_clear_error_gives_none() {
    for output in [
        "",
        "compiling\ndone",
        "warning: this failed once",
        "warning[old]: use a new version\n  --> a.yml:3:4",
        "tests: 0 failed, 12 passed",
        "Tests run: 5, Failures: 0",
        // Too far from the end to be the reason.
        "the first try failed\n1\n2\n3\n4\n5\n6",
    ] {
        assert_eq!(message(&(step("./x", output) + EXIT)), None, "{output}");
    }
    // Nothing says that this one failed.
    assert_eq!(message(&step("./x", "error: tried, then went on")), None);
}

#[test]
fn a_log_that_starts_in_the_middle_is_read() {
    let log = format!("error[E1]: a\n{EXIT}");
    assert_eq!(message(&log).as_deref(), Some("error[E1]: a"));
    assert_eq!(message("##[error]b\n").as_deref(), Some("b"));
}

#[test]
fn places_are_files_of_the_repository() {
    for (line, place) in [
        ("error[E1]: a\n  --> src/a.rs:3:5", Some(("src/a.rs", 3))),
        ("error: x in ./src/a.ts(3,5): b", Some(("src/a.ts", 3))),
        (
            "/home/runner/work/shop/shop/src/a.c:3:5: error: b",
            Some(("src/a.c", 3)),
        ),
        (
            "D:\\a\\shop\\shop\\src\\a.c:3:5: error: b",
            Some(("src/a.c", 3)),
        ),
        (
            "  File \"shop/a.py\", line 3, in b\nKeyError: 'c'",
            Some(("shop/a.py", 3)),
        ),
        ("error: in Dockerfile:3", Some(("Dockerfile", 3))),
        ("error: connect to db.shop.test:5432 failed", None),
        ("error: https://shop.test/a.js:3", None),
        ("error: /usr/lib/node/a.js:3:5", None),
        ("error: at node_modules/a/b.js:3:5", None),
        ("error: ../other/b.js:3:5", None),
        ("error: a.rs:0", None),
        ("error: a.rs:99999999999", None),
        ("error: a\n\nerror: other\n  --> src/b.rs:9:1", None),
    ] {
        let (_, finding) = found(&(step("./x", line) + EXIT)).expect(line);
        let place = place.map(|(path, line)| FilePlace {
            path: path.into(),
            line: Some(line),
        });
        assert_eq!(finding.place, place, "{line}");
    }
}
