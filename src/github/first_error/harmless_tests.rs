//! Errors that did no harm, and what follows after them.

use super::sure_tests::{action, in_log, read, sure, unsure};
use super::tests::{EXIT, found, log, note, step};
use super::*;

/// Whether the finding is sure although its message isn't the reason.
fn is_wrong(notes: &[Annotation], text: &str, reason: &str) -> bool {
    let log = log(text);
    let finding = first_error(notes, Some(&log)).unwrap_or_else(|| panic!("nothing in {text}"));
    let message = match finding.from {
        Source::Log(at) => log[at].text.clone(),
        Source::Annotation => finding.text[0].clone(),
    };
    finding.is_sure && message != reason
}

#[test]
fn a_harmless_error_is_never_sure() {
    let cache = "error: no cache found, building from scratch\nbuild ok\n";
    let mark = "##[error]harmless mark of a test\nok 1\n";
    let marks = "##[error]no cache, going on\nok\n##[error]Deploy: the bucket is gone";
    let after = |first: &str, output: &str| step("./x", &(first.to_string() + output)) + EXIT;
    let rows = [
        ("1", after(cache, "Upload failed.")),
        (
            "2",
            after(cache, "deploying\nerror: Command failed with exit code 3"),
        ),
        ("3", after(cache, "write /out/a: No space left on device")),
        ("4", after(mark, "error[E0425]: real")),
        ("4, a file", after(mark, "FAIL src/a.test.ts")),
        (
            "4, words",
            after(mark, "Deploy failed: the bucket is gone\nbye"),
        ),
        ("5, script", after("", marks)),
        ("5, action", action(marks)),
        (
            "6",
            after(
                "src/a.ts(1,2): error TS1: known\ntsc allowed to fail\n",
                "--- FAIL: TestTotal (0.00s)",
            ),
        ),
        (
            "6, tap",
            after("a.c:1:2: error: probe failed\n", "not ok 3 - adds"),
        ),
        (
            "7",
            after(
                "npm error code ECONNRESET\nonce more\n",
                "added 5 packages\nTotals differ",
            ),
        ),
        ("8", after(cache, "error: connection to 10.0.0.1 failed")),
        ("9", after(cache, "##[error]expected 3 passed, got 2")),
    ];
    let mut wrong: Vec<&str> = rows
        .iter()
        .filter(|(_, text)| is_wrong(&[], text, "expected 3 passed, got 2"))
        .map(|(name, _)| *name)
        .collect();
    let note = note("harmless mark of a test");
    if is_wrong(&[note], &rows[3].1, "") {
        wrong.push("4, annotation");
    }
    assert_eq!(wrong, [""; 0]);
}

#[test]
fn marks_of_one_list_are_sure() {
    for output in [
        "##[error]no price\n##[error]no shop\nbye",
        "##[error]a.go:3:2: no module b\n\tgo get b\n##[error]a.go:4:2: no module c\n\tgo get c",
        "##[error]no price\nchecked\n##[error]failed: no price",
    ] {
        let (_, is_sure) = read(output);
        assert!(is_sure, "{output}");
        assert!(in_log(&action(output)).1, "{output}");
    }
    // What a script says later can be the reason. An action fails by its marks.
    let output = "##[error]no price\nerror: later";
    assert_eq!(read(output), unsure("no price"));
    assert_eq!(in_log(&action(output)), sure("no price"));
}

#[test]
fn only_what_belongs_to_an_error_may_follow_it() {
    for (output, is_sure) in [
        ("error: disk full\n  in /tmp\n\n  at a.js:3", true),
        ("TypeError: no price\nat total (a.js:3:1)", true),
        (
            "error: disk full\n\nERROR: failed to deploy: disk full",
            true,
        ),
        (
            "error: disk full\nerror: Recipe `a` failed with exit code 1",
            true,
        ),
        ("error: disk full\nbye", false),
        ("a.go:1:2: listening\nerror: disk full", false),
    ] {
        assert_eq!(read(output).1, is_sure, "{output}");
    }
}

#[test]
fn only_a_tally_counts() {
    for text in [
        "connection to 10.0.0.1 failed",
        "10.0.0.1 failed",
        "localhost:8080 failed",
        "step 3 failed",
        "expected 3 passed, but 2 failed",
    ] {
        // As a hint it loses against an error, as a summary it would too.
        let output = format!("error: early\n1\n2\n{text}");
        assert_eq!(read(&output), unsure(text));
    }
    for text in [
        "Tests  1 failed | 1343 passed | 205 skipped (1549)",
        "= 1 failed, 38619 passed, 214 xfailed in 1336.56s (0:22:16) =",
        "Summary [ 216.810s] 8348 tests run: 8347 passed (1 slow), 1 failed, 10 skipped",
    ] {
        let output = format!("error: early\n1\n2\n{text}");
        assert_eq!(read(&output), unsure("error: early"), "{text}");
    }
    // GitHub marked it, so it says something.
    for text in ["2 passed, 0 failed", "warning: unused"] {
        assert_eq!(read(&format!("##[error]{text}")).0, text);
    }
}

#[test]
fn a_quoted_command_that_exited_is_no_reason() {
    let text = "error: no shop\n\"pnpm build\" exited with 1";
    assert_eq!(read(text), sure("error: no shop"));
    let alone = step("./x", "ERROR: \"pnpm build\" exited with 1") + EXIT;
    assert!(found(&alone).is_none());
    let other = "error: disk full, backup exited with 1";
    assert_eq!(read(other), unsure(other));
}
