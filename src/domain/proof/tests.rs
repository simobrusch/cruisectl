//! A commit with one test, one changed line and one check, all of them fine.
//! Each test changes one thing about it.

use super::*;
use crate::domain::checks::tests::check;
use crate::domain::{ChangeBody, ChangeKind, CheckState, FileChange, Hunk, Row, RowKind};

const VISA: &str = "Visa works";
const PAY: &str = "src/pay.rs";

fn head() -> Sha {
    Sha("a1b2c3".into())
}

fn before() -> Sha {
    Sha("0f0f0f".into())
}

fn job(name: &str) -> CiJob {
    CiJob {
        check: name.into(),
        job: Some(1),
        url: None,
    }
}

fn head_test(path: &str, name: &str) -> HeadTest {
    HeadTest {
        path: path.into(),
        name: name.into(),
        line: 12,
        is_skipped: false,
    }
}

fn found(tests: &[HeadTest]) -> HeadTests {
    HeadTests {
        commit: head(),
        found: tests.to_vec(),
        unread: Vec::new(),
    }
}

/// A file that may have `takes_visa`.
fn maybe_in(path: &str) -> Unread {
    Unread {
        path: path.into(),
        name: "takes_visa".into(),
        why: "it is too large",
    }
}

/// A result of the test `takes_visa` without its file.
fn result(end: TestEnd) -> TestResult {
    TestResult {
        path: None,
        name: "takes_visa".into(),
        case: None,
        end,
    }
}

fn case(name: &str, end: TestEnd) -> TestResult {
    TestResult {
        case: Some(name.into()),
        ..result(end)
    }
}

fn result_in(path: &str, end: TestEnd) -> TestResult {
    TestResult {
        path: Some(path.into()),
        ..result(end)
    }
}

fn ours(results: &[TestResult]) -> TestRun {
    TestRun {
        commit: head(),
        by: RunBy::Us,
        is_whole: true,
        results: results.to_vec(),
    }
}

/// Its log ends too early.
fn cut(run: TestRun) -> TestRun {
    TestRun {
        is_whole: false,
        ..run
    }
}

fn in_ci(results: &[TestResult]) -> TestRun {
    TestRun {
        by: RunBy::Ci(job("test")),
        ..ours(results)
    }
}

fn row(kind: RowKind, old: Option<u32>, new: Option<u32>) -> Row {
    let text = "text".into();
    Row {
        kind,
        old,
        new,
        text,
    }
}

/// Line 7 is new, line 6 stands before it, and an old line 7 is gone.
fn change(path: &str) -> FileChange {
    let lines = vec![
        row(RowKind::Same, Some(6), Some(6)),
        row(RowKind::Removed, Some(7), None),
        row(RowKind::Added, None, Some(7)),
        row(RowKind::NoNewline, None, None),
    ];
    let header = "@@ -6,2 +6,2 @@".into();
    FileChange {
        path: path.into(),
        old_path: None,
        kind: ChangeKind::Modified,
        added: 1,
        removed: 1,
        body: ChangeBody::Rows(vec![Hunk { header, lines }]),
    }
}

fn changes() -> Changes {
    Changes {
        head: head(),
        files: vec![change(PAY)],
        is_cut: false,
    }
}

fn facts() -> ProofFacts {
    ProofFacts {
        head: head(),
        criteria: vec![CriterionId::of(VISA)],
        tests: Some(found(&[head_test(PAY, "takes_visa")])),
        runs: vec![ours(&[result(TestEnd::Passed)])],
        has_all_runs: true,
        changes: Some(changes()),
        checks: Some(HeadChecks {
            commit: head(),
            all: vec![check("build", CheckState::Passed)],
        }),
    }
}

fn with_tests(tests: &[HeadTest]) -> ProofFacts {
    ProofFacts {
        tests: Some(found(tests)),
        ..facts()
    }
}

fn with_runs(runs: &[TestRun]) -> ProofFacts {
    ProofFacts {
        runs: runs.to_vec(),
        ..facts()
    }
}

fn with_checks(all: Vec<Check>) -> ProofFacts {
    let commit = head();
    ProofFacts {
        checks: Some(HeadChecks { commit, all }),
        ..facts()
    }
}

fn with_changes(changes: Changes) -> ProofFacts {
    ProofFacts {
        changes: Some(changes),
        ..facts()
    }
}

fn proposal(target: Target) -> Proposal {
    Proposal {
        criterion: CriterionId::of(VISA),
        commit: head(),
        answer: Answer::Met,
        target: Some(target),
        dispute: None,
    }
}

fn test_in(path: &str, name: &str) -> Proposal {
    let (path, name) = (path.into(), name.into());
    proposal(Target::Test { path, name })
}

fn takes_visa() -> Proposal {
    test_in(PAY, "takes_visa")
}

fn line(path: &str, line: u32) -> Proposal {
    let path = path.into();
    proposal(Target::Change { path, line })
}

fn check_named(name: &str) -> Proposal {
    proposal(Target::Check { name: name.into() })
}

fn holds(where_seen: Seen) -> ProofState {
    ProofState::Holds { where_seen }
}

fn test_seen(by: RunBy) -> ProofState {
    holds(Seen::Test { line: 12, by })
}

fn missing(why: Why) -> ProofState {
    ProofState::Missing(why)
}

#[test]
fn a_test_that_passed_says_who_ran_it() {
    let passed = [result(TestEnd::Passed)];
    let ci = RunBy::Ci(job("test"));
    let cases = [
        (vec![ours(&passed)], RunBy::Us),
        (vec![in_ci(&passed)], ci.clone()),
        // CI is the one that others can look at too.
        (vec![ours(&passed), in_ci(&passed)], ci),
    ];

    for (runs, by) in cases {
        assert_eq!(verify(&takes_visa(), &with_runs(&runs)), test_seen(by));
    }
}

#[test]
fn a_made_up_test_is_no_proof() {
    let made_up = [
        test_in(PAY, "takes_amex"),
        test_in("src/card.rs", "takes_visa"),
        // Only the whole name counts.
        test_in(PAY, "visa"),
        test_in(PAY, "tests::takes_visa"),
        test_in(PAY, ""),
    ];
    let named = ["takes_amex", "visa", "tests::takes_visa", ""].map(|name| TestResult {
        name: name.into(),
        ..result(TestEnd::Passed)
    });
    // That a run names it doesn't help.
    let facts = with_runs(&[ours(&named), ours(&[result(TestEnd::Passed)])]);

    for proposal in made_up {
        let state = verify(&proposal, &facts);
        assert_eq!(state, missing(Why::NotThere));
    }
}

#[test]
fn a_file_that_could_not_be_read_is_not_called_empty() {
    let unread = HeadTests {
        unread: vec![maybe_in(PAY)],
        ..found(&[])
    };
    let with = |tests| ProofFacts { tests, ..facts() };

    // Another one may be in the part that nobody could read.
    let partly = HeadTests {
        unread: vec![maybe_in(PAY)],
        ..found(&[head_test(PAY, "takes_visa")])
    };
    let of_before = HeadTests {
        commit: before(),
        ..found(&[head_test(PAY, "takes_visa")])
    };
    for tests in [None, Some(unread.clone()), Some(partly), Some(of_before)] {
        let runs = vec![ours(&[result_in(PAY, TestEnd::Passed)])];
        let facts = ProofFacts {
            runs,
            ..with(tests)
        };
        assert_eq!(verify(&takes_visa(), &facts), missing(Why::NotRead));
    }
    // It says nothing about another file.
    let state = verify(&test_in("src/card.rs", "takes_visa"), &with(Some(unread)));
    assert_eq!(state, missing(Why::NotThere));
}

#[test]
fn a_doubt_about_another_name_says_nothing() {
    let other = |path: &str| Unread {
        name: "takes_amex".into(),
        ..maybe_in(path)
    };
    for path in [PAY, "src/card.zig"] {
        let tests = HeadTests {
            unread: vec![other(path)],
            ..found(&[head_test(PAY, "takes_visa")])
        };
        let facts = ProofFacts {
            tests: Some(tests),
            ..facts()
        };
        assert_eq!(verify(&takes_visa(), &facts), test_seen(RunBy::Us));
        let amex = verify(&test_in(path, "takes_amex"), &facts);
        assert_eq!(amex, missing(Why::NotRead));
    }
}

#[test]
fn a_skipped_test_is_no_proof() {
    let marked = HeadTest {
        is_skipped: true,
        ..head_test(PAY, "takes_visa")
    };
    let skipped = [
        // Somebody asked for it once.
        with_tests(&[marked]),
        with_runs(&[ours(&[result(TestEnd::Skipped)])]),
        // One of its cases was left out.
        with_runs(&[ours(&[result(TestEnd::Passed), result(TestEnd::Skipped)])]),
    ];

    for facts in skipped {
        assert_eq!(verify(&takes_visa(), &facts), missing(Why::Skipped));
    }
}

/// It may only be for one system.
#[test]
fn a_test_that_one_run_skips_can_pass_in_another() {
    let runs = [
        in_ci(&[result(TestEnd::Skipped)]),
        ours(&[result(TestEnd::Passed)]),
    ];

    let state = verify(&takes_visa(), &with_runs(&runs));

    assert_eq!(state, test_seen(RunBy::Us));
}

#[test]
fn green_without_names_is_not_seen() {
    let other = TestResult {
        name: "takes_amex".into(),
        ..result(TestEnd::Passed)
    };
    let of_before = TestRun {
        commit: before(),
        ..ours(&[result(TestEnd::Passed)])
    };
    let runs = [
        vec![],
        vec![in_ci(&[])],
        vec![ours(&[other])],
        vec![of_before],
    ];

    for runs in runs {
        let state = verify(&takes_visa(), &with_runs(&runs));
        assert_eq!(state, missing(Why::NotSeen), "{runs:?}");
    }
}

#[test]
fn a_pass_never_hides_a_failure() {
    let passed = || result(TestEnd::Passed);
    let failed = || result(TestEnd::Failed);
    let runs = [
        vec![ours(&[failed()])],
        vec![ours(&[passed(), failed()])],
        vec![ours(&[passed()]), in_ci(&[failed()])],
        vec![in_ci(&[failed()]), ours(&[passed()])],
    ];

    for runs in runs {
        let state = verify(&takes_visa(), &with_runs(&runs));
        assert_eq!(state, missing(Why::Failed), "{runs:?}");
    }
}

#[test]
fn a_test_of_the_same_name_elsewhere_is_no_proof() {
    let both = found(&[
        head_test(PAY, "takes_visa"),
        head_test("src/card.rs", "takes_visa"),
    ]);
    // Maybe the other one is in there.
    let maybe = HeadTests {
        unread: vec![maybe_in("src/card.zig")],
        ..found(&[head_test(PAY, "takes_visa")])
    };
    let twice = found(&[head_test(PAY, "takes_visa"), head_test(PAY, "takes_visa")]);
    let without_file = result(TestEnd::Passed);
    let with_file = result_in(PAY, TestEnd::Passed);
    let several = missing(Why::SeveralTests);
    let cases = [
        (&both, &without_file, several.clone()),
        (&maybe, &without_file, several.clone()),
        (&twice, &with_file, several),
        (&both, &with_file, test_seen(RunBy::Us)),
        (&maybe, &with_file, test_seen(RunBy::Us)),
    ];

    for (tests, result, state) in cases {
        let facts = ProofFacts {
            tests: Some(tests.clone()),
            ..with_runs(&[ours(std::slice::from_ref(result))])
        };
        assert_eq!(verify(&takes_visa(), &facts), state, "{tests:?}");
    }
}

/// Beside it, the same run has a result that may be of the other test.
#[test]
fn a_failure_with_a_file_is_certain() {
    let unclear = result(TestEnd::Passed);
    let facts = ProofFacts {
        runs: vec![
            in_ci(&[result_in(PAY, TestEnd::Failed), unclear]),
            ours(&[result_in(PAY, TestEnd::Passed)]),
        ],
        ..with_tests(&[
            head_test(PAY, "takes_visa"),
            head_test("src/card.rs", "takes_visa"),
        ])
    };

    assert_eq!(verify(&takes_visa(), &facts), missing(Why::Failed));
}

#[test]
fn a_failure_that_may_be_of_the_test_stops_the_proof() {
    let namesake = [
        head_test(PAY, "takes_visa"),
        head_test("src/card.rs", "takes_visa"),
    ];
    let maybe = HeadTests {
        unread: vec![maybe_in("src/card.zig")],
        ..found(&namesake[..1])
    };
    let failed_in = |path| result_in(path, TestEnd::Failed);
    let cases = [
        (found(&namesake), result(TestEnd::Failed)),
        (maybe, result(TestEnd::Failed)),
        // No test of the commit is there, so the name of the file is in doubt.
        (found(&namesake[..1]), failed_in("./src/pay.rs")),
        (found(&namesake[..1]), failed_in("pay.rs")),
        (found(&namesake), failed_in("/home/work/pay/src/pay.rs")),
    ];

    for (tests, failure) in cases {
        let whole = in_ci(&[failure]);
        for ci in [whole.clone(), cut(whole)] {
            let facts = ProofFacts {
                tests: Some(tests.clone()),
                ..with_runs(&[ci, ours(&[result_in(PAY, TestEnd::Passed)])])
            };
            let state = verify(&takes_visa(), &facts);
            assert_eq!(state, missing(Why::SeveralTests), "{facts:?}");
        }
    }
}

#[test]
fn a_skip_that_may_be_of_the_test_stops_the_proof() {
    let in_file = |case_name: &str, end| TestResult {
        path: Some(PAY.into()),
        ..case(case_name, end)
    };
    let visa = in_file("visa", TestEnd::Passed);
    let skipped = |case_name: &str| case(case_name, TestEnd::Skipped);
    // Another case in another run, and the same case in the same run.
    let runs = [
        vec![ours(std::slice::from_ref(&visa)), in_ci(&[skipped("amex")])],
        vec![ours(&[visa.clone(), skipped("visa")])],
    ];
    let one = head_test(PAY, "takes_visa");
    let namesake = found(&[one.clone(), head_test("src/card.rs", "takes_visa")]);
    let maybe = HeadTests {
        unread: vec![maybe_in("src/card.zig")],
        ..found(&[one])
    };

    for runs in runs {
        for (tests, why) in [
            (facts().tests, Why::Skipped),
            (Some(namesake.clone()), Why::SeveralTests),
            (Some(maybe.clone()), Why::SeveralTests),
        ] {
            let facts = ProofFacts {
                tests,
                ..with_runs(&runs)
            };
            let state = verify(&takes_visa(), &facts);
            assert_eq!(state, missing(why), "{facts:?}");
        }
    }
    // A sure pass of the same case in another run answers for it.
    let facts = ProofFacts {
        tests: Some(namesake),
        ..with_runs(&[ours(&[visa]), in_ci(&[skipped("visa")])])
    };
    assert_eq!(verify(&takes_visa(), &facts), test_seen(RunBy::Us));
}

#[test]
fn what_is_surely_of_another_test_says_nothing() {
    let tests = HeadTests {
        unread: vec![maybe_in("src/card.zig")],
        ..found(&[
            head_test(PAY, "takes_visa"),
            head_test("src/card.rs", "takes_visa"),
        ])
    };
    let with = |results: &[TestResult]| ProofFacts {
        tests: Some(tests.clone()),
        ..with_runs(&[ours(results)])
    };
    let passed = result_in(PAY, TestEnd::Passed);

    for other in ["src/card.rs", "src/card.zig"] {
        let facts = with(&[passed.clone(), result_in(other, TestEnd::Failed)]);
        assert_eq!(verify(&takes_visa(), &facts), test_seen(RunBy::Us));
        let facts = with(&[result_in(other, TestEnd::Passed)]);
        assert_eq!(verify(&takes_visa(), &facts), missing(Why::NotSeen));
    }
}

/// Nobody sees what it leaves out.
#[test]
fn a_run_that_was_cut_proves_nothing() {
    let passed = result(TestEnd::Passed);
    let whole = |runs: &[TestRun]| with_runs(runs);
    let without_some = |runs: &[TestRun]| ProofFacts {
        has_all_runs: false,
        ..with_runs(runs)
    };
    let (passed, skipped) = (&[passed], &[result(TestEnd::Skipped)]);
    let unread = [
        whole(&[cut(ours(passed))]),
        whole(&[cut(ours(&[]))]),
        // It may have passed in the part that is missing.
        whole(&[ours(skipped), cut(in_ci(&[]))]),
        whole(&[cut(in_ci(&[])), ours(&[])]),
        without_some(&[]),
        without_some(&[ours(skipped)]),
        // One of its cases is only in a part.
        whole(&[
            ours(&[case("visa", TestEnd::Passed)]),
            cut(in_ci(&[case("amex", TestEnd::Passed)])),
        ]),
    ];
    for facts in unread {
        let state = verify(&takes_visa(), &facts);
        assert_eq!(state, missing(Why::NotRead), "{facts:?}");
    }

    for facts in [
        whole(&[cut(in_ci(passed)), ours(passed)]),
        without_some(&[ours(passed)]),
    ] {
        assert_eq!(verify(&takes_visa(), &facts), test_seen(RunBy::Us));
    }
    let facts = with_runs(&[cut(in_ci(&[result(TestEnd::Failed)])), ours(passed)]);
    assert_eq!(verify(&takes_visa(), &facts), missing(Why::Failed));
}

#[test]
fn each_case_of_a_test_has_to_pass_somewhere() {
    let visa = |end| case("visa", end);
    let amex = |end| case("amex", end);
    let (passed, skipped) = (TestEnd::Passed, TestEnd::Skipped);
    let ci = RunBy::Ci(job("test"));
    let cases = [
        // One job for each case.
        (
            vec![in_ci(&[visa(passed)]), in_ci(&[amex(skipped)])],
            missing(Why::Skipped),
        ),
        (
            vec![in_ci(&[visa(passed)]), in_ci(&[amex(passed)])],
            test_seen(ci),
        ),
        // The run that has all of them says more.
        (
            vec![
                in_ci(&[visa(passed), amex(skipped)]),
                ours(&[visa(passed), amex(passed)]),
            ],
            test_seen(RunBy::Us),
        ),
        (
            vec![ours(&[visa(passed), visa(skipped)])],
            missing(Why::Skipped),
        ),
        (
            vec![ours(&[visa(passed), amex(TestEnd::Failed)])],
            missing(Why::Failed),
        ),
    ];

    for (runs, state) in cases {
        assert_eq!(verify(&takes_visa(), &with_runs(&runs)), state, "{runs:?}");
    }
}

#[test]
fn a_doubtful_name_is_named_before_a_skip() {
    let facts = ProofFacts {
        runs: vec![
            ours(&[result_in(PAY, TestEnd::Skipped)]),
            in_ci(&[result(TestEnd::Passed)]),
        ],
        ..with_tests(&[
            head_test(PAY, "takes_visa"),
            head_test("src/card.rs", "takes_visa"),
        ])
    };

    let state = verify(&takes_visa(), &facts);

    assert_eq!(state, missing(Why::SeveralTests));
}

#[test]
fn only_a_changed_line_is_a_proof() {
    assert_eq!(verify(&line(PAY, 7), &facts()), holds(Seen::Change));

    for made_up in [line(PAY, 6), line(PAY, 8), line("src/card.rs", 7)] {
        let state = verify(&made_up, &facts());
        assert_eq!(state, missing(Why::NotThere));
    }
}

#[test]
fn an_empty_line_is_no_proof() {
    for text in ["", " \t", "\u{200b}"] {
        let added = Row {
            text: text.into(),
            ..row(RowKind::Added, None, Some(7))
        };
        let hunk = Hunk {
            header: String::new(),
            lines: vec![added],
        };
        let file = FileChange {
            body: ChangeBody::Rows(vec![hunk]),
            ..change(PAY)
        };
        let facts = with_changes(Changes {
            files: vec![file],
            ..changes()
        });
        assert_eq!(verify(&line(PAY, 7), &facts), missing(Why::NotThere));
    }
}

#[test]
fn changes_that_could_not_be_read_are_not_called_none() {
    let with_body = |body: ChangeBody| {
        let file = FileChange {
            body,
            ..change(PAY)
        };
        with_changes(Changes {
            files: vec![file],
            ..changes()
        })
    };
    let hunk = Hunk {
        header: String::new(),
        lines: vec![row(RowKind::Cut, None, None)],
    };
    let unread = [
        ProofFacts {
            changes: None,
            ..facts()
        },
        with_changes(Changes {
            head: before(),
            ..changes()
        }),
        with_changes(Changes {
            files: Vec::new(),
            is_cut: true,
            ..changes()
        }),
        with_body(ChangeBody::TooLarge),
        with_body(ChangeBody::NoPatch),
        with_body(ChangeBody::Unreadable),
        with_body(ChangeBody::Rows(vec![hunk])),
    ];
    for facts in unread {
        assert_eq!(verify(&line(PAY, 7), &facts), missing(Why::NotRead));
    }

    for body in [ChangeBody::OnlyRenamed, ChangeBody::Binary] {
        let state = verify(&line(PAY, 7), &with_body(body));
        assert_eq!(state, missing(Why::NotThere));
    }
    // What was read still counts.
    let cut = Changes {
        is_cut: true,
        ..changes()
    };
    let facts = with_changes(cut);
    assert_eq!(verify(&line(PAY, 7), &facts), holds(Seen::Change));
    assert_eq!(verify(&line(PAY, 8), &facts), missing(Why::NotThere));
}

#[test]
fn only_a_check_that_passed_is_a_proof() {
    let cases = [
        (CheckState::Passed, holds(Seen::Check(job("build")))),
        (CheckState::Failed, missing(Why::Failed)),
        (CheckState::Cancelled, missing(Why::Failed)),
        (CheckState::Skipped, missing(Why::Skipped)),
        (CheckState::Neutral, missing(Why::Skipped)),
        (CheckState::Running, missing(Why::NotSeen)),
        (CheckState::Stale, missing(Why::NotSeen)),
        (CheckState::AwaitingApproval, missing(Why::NotSeen)),
        (CheckState::Other, missing(Why::NotSeen)),
    ];
    for (state, expected) in cases {
        let facts = with_checks(vec![check("build", state)]);
        assert_eq!(verify(&check_named("build"), &facts), expected, "{state:?}");
    }

    let state = verify(&check_named("deploy"), &facts());
    assert_eq!(state, missing(Why::NotThere));
    let of_before = HeadChecks {
        commit: before(),
        all: vec![check("build", CheckState::Passed)],
    };
    for checks in [None, Some(of_before)] {
        let facts = ProofFacts { checks, ..facts() };
        let state = verify(&check_named("build"), &facts);
        assert_eq!(state, missing(Why::NotRead));
    }
}

#[test]
fn every_check_of_the_name_has_to_pass() {
    let of_other_workflow = |state| Check {
        workflow_id: Some(2),
        ..check("build", state)
    };
    let cases = [
        (CheckState::Failed, Why::Failed),
        (CheckState::Skipped, Why::Skipped),
        (CheckState::Running, Why::NotSeen),
    ];
    for (state, why) in cases {
        let checks = vec![check("build", CheckState::Passed), of_other_workflow(state)];
        let state = verify(&check_named("build"), &with_checks(checks));
        assert_eq!(state, missing(why));
    }
}

#[test]
fn only_the_newest_attempt_of_a_check_counts() {
    let newer = Check {
        attempt: Some(2),
        job: Some(5),
        url: Some("https://github.com/shop/pay/actions/runs/1/job/5".into()),
        ..check("build", CheckState::Passed)
    };
    let log = CiJob {
        job: newer.job,
        url: newer.url.clone(),
        ..job("build")
    };
    let checks = vec![check("build", CheckState::Failed), newer];

    let state = verify(&check_named("build"), &with_checks(checks));

    assert_eq!(state, holds(Seen::Check(log)));
}

#[test]
fn a_new_commit_makes_proofs_old() {
    let targets = [
        takes_visa(),
        line(PAY, 7),
        check_named("build"),
        Proposal {
            target: None,
            ..takes_visa()
        },
    ];
    for proposal in targets {
        let of_before = Proposal {
            commit: before(),
            ..proposal
        };
        assert_eq!(verify(&of_before, &facts()), ProofState::Old);
        let [proof] = &proofs(&[of_before], &facts())[..] else {
            panic!("one criterion, one proof");
        };
        assert_eq!(proof.state, ProofState::Old);
    }
}

#[test]
fn without_a_known_commit_nothing_holds() {
    let nobody_knows = Sha(" ".into());
    let facts = ProofFacts {
        head: nobody_knows.clone(),
        checks: Some(HeadChecks {
            commit: nobody_knows.clone(),
            all: vec![check("build", CheckState::Passed)],
        }),
        ..facts()
    };
    let proposal = Proposal {
        commit: nobody_knows,
        ..check_named("build")
    };

    assert_eq!(verify(&proposal, &facts), missing(Why::NotRead));
}

#[test]
fn a_changed_criterion_loses_its_proof() {
    let changed = CriterionId::of("Visa and Amex work");
    let facts = ProofFacts {
        criteria: vec![changed.clone()],
        ..facts()
    };

    assert_eq!(verify(&takes_visa(), &facts), ProofState::Old);
    let none = Proof {
        criterion: changed,
        target: None,
        state: missing(Why::NotReviewed),
        disputes: Vec::new(),
    };
    assert_eq!(proofs(&[takes_visa()], &facts), [none]);
}

#[test]
fn a_criterion_is_known_by_its_words() {
    let id = CriterionId::of("Given a café,\nwhen I pay, it works");
    let same = [
        "  Given a café, when I  pay,\n\n it works\n",
        "Given a cafe\u{301}, when I pay, it\u{a0}works",
    ];
    for text in same {
        assert_eq!(CriterionId::of(text), id);
    }

    let others = [
        "Given a cafe, when I pay, it works",
        "given a café, when I pay, it works",
        "Given a café, when I pay, it works.",
        "",
    ];
    for text in others {
        assert_ne!(CriterionId::of(text), id);
    }
    assert_ne!(CriterionId::of("10 m²"), CriterionId::of("10 m2"));
}

/// If this test fails, users lose their proofs with the update.
#[test]
fn the_id_of_a_criterion_never_changes_by_itself() {
    let id = CriterionId::of(VISA);

    assert_eq!(
        id.0,
        "158adf5f5a6c1b334cb14183b40badee3d038f69c792948029e370e9631b13b6"
    );
}

#[test]
fn a_dispute_is_shown_with_the_proof() {
    let words = || Some("The test never pays".to_owned());
    let of = |proposal: Proposal| Proposal {
        dispute: words(),
        ..proposal
    };
    let cases = [
        (of(takes_visa()), test_seen(RunBy::Us)),
        (of(check_named("deploy")), missing(Why::NotThere)),
        (
            of(Proposal {
                target: None,
                ..takes_visa()
            }),
            missing(Why::NoTarget),
        ),
    ];

    for (proposal, state) in cases {
        let proof = Proof {
            criterion: proposal.criterion.clone(),
            target: proposal.target.clone(),
            state,
            disputes: words().into_iter().collect(),
        };
        assert_eq!(proofs(&[proposal], &facts()), [proof]);
    }
}

/// The one that holds must not hide that somebody doubts it.
#[test]
fn every_dispute_stays_once() {
    let doubt = |words: &str| Proposal {
        dispute: Some(words.into()),
        ..check_named("deploy")
    };
    let proposals = [
        doubt(""),
        doubt(" \u{200b}\n"),
        doubt("Nobody pays here"),
        takes_visa(),
        doubt("It never ran"),
        doubt("Nobody pays here"),
    ];

    let found = proofs(&proposals, &facts());

    let proof = Proof {
        criterion: CriterionId::of(VISA),
        target: takes_visa().target,
        state: test_seen(RunBy::Us),
        disputes: vec!["Nobody pays here".into(), "It never ran".into()],
    };
    assert_eq!(found, [proof]);
}

#[test]
fn only_a_criterion_that_is_met_has_a_proof() {
    let with = |answer| Proposal {
        answer,
        ..line(PAY, 7)
    };
    let cases = [(Answer::NotMet, Why::NotMet), (Answer::Unsure, Why::Unsure)];
    for (answer, why) in cases {
        let [with_target, without] = [with(answer).target, None].map(|target| Proposal {
            target,
            ..with(answer)
        });
        assert_eq!(verify(&with_target, &facts()), missing(why));
        assert_eq!(verify(&without, &facts()), missing(why));
    }

    // Whoever says that it isn't met is heard first.
    let proposals = [
        takes_visa(),
        check_named("deploy"),
        with(Answer::Unsure),
        with(Answer::NotMet),
    ];
    let not_met = Proof {
        criterion: CriterionId::of(VISA),
        target: line(PAY, 7).target,
        state: missing(Why::NotMet),
        disputes: Vec::new(),
    };
    assert_eq!(proofs(&proposals, &facts()), [not_met]);
    let found = proofs(&[with(Answer::Unsure), takes_visa()], &facts());
    assert_eq!(found[0].state, test_seen(RunBy::Us));
}

#[test]
fn of_old_reviews_only_the_newest_counts() {
    let of = |commit: &str, proposal: Proposal, words: &str| Proposal {
        commit: Sha(commit.into()),
        dispute: Some(words.into()),
        ..proposal
    };
    let proposals = [
        of("first", line(PAY, 7), "Taken back since"),
        of("second", takes_visa(), "Still in doubt"),
        Proposal {
            criterion: CriterionId::of("Amex works"),
            ..of("third", takes_visa(), "About something else")
        },
    ];

    let proof = Proof {
        criterion: CriterionId::of(VISA),
        target: takes_visa().target,
        state: ProofState::Old,
        disputes: vec!["Still in doubt".into()],
    };
    assert_eq!(proofs(&proposals, &facts()), [proof]);
}

#[test]
fn each_criterion_has_one_proof() {
    let amex = CriterionId::of("Amex works");
    let facts = ProofFacts {
        criteria: vec![amex.clone(), CriterionId::of(VISA)],
        ..facts()
    };
    let of_before = Proposal {
        commit: before(),
        dispute: Some("Solved since".into()),
        ..takes_visa()
    };
    let cases = [
        (vec![takes_visa()], test_seen(RunBy::Us)),
        // The first that holds, wherever it stands.
        (
            vec![check_named("deploy"), takes_visa(), line(PAY, 7)],
            test_seen(RunBy::Us),
        ),
        (
            vec![check_named("deploy"), line(PAY, 6)],
            missing(Why::NotThere),
        ),
        // An older review says nothing any more, not even a doubt.
        (
            vec![of_before.clone(), check_named("deploy")],
            missing(Why::NotThere),
        ),
        // The branch went back to a commit that was reviewed before.
        (
            vec![check_named("deploy"), of_before],
            missing(Why::NotThere),
        ),
    ];

    for (proposals, state) in cases {
        let found = proofs(&proposals, &facts);

        let ids: Vec<_> = found.iter().map(|proof| &proof.criterion).collect();
        assert_eq!(ids, facts.criteria.iter().collect::<Vec<_>>());
        assert_eq!(found[0].state, missing(Why::NotReviewed));
        assert_eq!(found[1].state, state);
        assert!(found[1].disputes.is_empty());
    }
}

#[test]
fn debug_leaves_out_the_words_of_agents() {
    let secret = "s3cret";
    let targets = [
        test_in(secret, secret),
        line(secret, 7),
        check_named(secret),
    ];
    for proposal in targets {
        let proposal = Proposal {
            dispute: Some(secret.into()),
            ..proposal
        };
        let found = proofs(std::slice::from_ref(&proposal), &facts());

        let shown = format!("{:?} {proposal:?} {found:?}", proposal.target);

        assert!(!shown.contains(secret), "{shown}");
        assert!(shown.contains("NotThere"), "{shown}");
    }
}

/// The database keeps them. If this test fails, a newer version can't read what
/// an older one has saved.
#[test]
fn saved_proofs_stay_readable() -> serde_json::Result<()> {
    let id = || CriterionId("c1".into());
    let proof = |target, state| Proof {
        criterion: id(),
        target,
        state,
        disputes: vec!["No".into()],
    };
    let named = |proposal: Proposal| proposal.target;
    let in_ci = RunBy::Ci(job("test"));
    let proofs = vec![
        proof(named(takes_visa()), test_seen(in_ci)),
        proof(named(takes_visa()), test_seen(RunBy::Us)),
        proof(named(line(PAY, 7)), holds(Seen::Change)),
        proof(
            named(check_named("build")),
            holds(Seen::Check(job("build"))),
        ),
        proof(None, ProofState::Old),
    ];
    let saved = [
        r#"{"criterion":"c1","target":{"Test":{"path":"src/pay.rs","name":"takes_visa"}},"state":{"Holds":{"where_seen":{"Test":{"line":12,"by":{"Ci":{"check":"test","job":1,"url":null}}}}}},"disputes":["No"]}"#,
        r#"{"criterion":"c1","target":{"Test":{"path":"src/pay.rs","name":"takes_visa"}},"state":{"Holds":{"where_seen":{"Test":{"line":12,"by":"Us"}}}},"disputes":["No"]}"#,
        r#"{"criterion":"c1","target":{"Change":{"path":"src/pay.rs","line":7}},"state":{"Holds":{"where_seen":"Change"}},"disputes":["No"]}"#,
        r#"{"criterion":"c1","target":{"Check":{"name":"build"}},"state":{"Holds":{"where_seen":{"Check":{"check":"build","job":1,"url":null}}}},"disputes":["No"]}"#,
        r#"{"criterion":"c1","target":null,"state":"Old","disputes":["No"]}"#,
    ];
    let saved = format!("[{}]", saved.join(","));
    assert_eq!(serde_json::to_string(&proofs)?, saved);
    assert_eq!(serde_json::from_str::<Vec<Proof>>(&saved)?, proofs);

    let reasons = vec![
        missing(Why::NotReviewed),
        missing(Why::NotMet),
        missing(Why::Unsure),
        missing(Why::NoTarget),
        missing(Why::NotThere),
        missing(Why::Skipped),
        missing(Why::Failed),
        missing(Why::NotSeen),
        missing(Why::SeveralTests),
        missing(Why::NotRead),
    ];
    let saved = r#"[{"Missing":"NotReviewed"},{"Missing":"NotMet"},{"Missing":"Unsure"},{"Missing":"NoTarget"},{"Missing":"NotThere"},{"Missing":"Skipped"},{"Missing":"Failed"},{"Missing":"NotSeen"},{"Missing":"SeveralTests"},{"Missing":"NotRead"}]"#;
    assert_eq!(serde_json::to_string(&reasons)?, saved);
    assert_eq!(serde_json::from_str::<Vec<ProofState>>(saved)?, reasons);

    let with = |answer| Proposal {
        criterion: id(),
        answer,
        target: None,
        dispute: Some("No".into()),
        ..takes_visa()
    };
    let proposals = vec![
        with(Answer::Met),
        with(Answer::NotMet),
        with(Answer::Unsure),
    ];
    let saved = ["Met", "NotMet", "Unsure"].map(|answer| {
        format!(
            r#"{{"criterion":"c1","commit":"a1b2c3","answer":"{answer}","target":null,"dispute":"No"}}"#
        )
    });
    let saved = format!("[{}]", saved.join(","));
    assert_eq!(serde_json::to_string(&proposals)?, saved);
    assert_eq!(serde_json::from_str::<Vec<Proposal>>(&saved)?, proposals);
    Ok(())
}
