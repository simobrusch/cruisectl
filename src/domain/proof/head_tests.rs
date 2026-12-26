//! From the files of a commit to a proof.

use super::*;
use crate::domain::weakened::{Budget, Text};

const PAY: &str = "src/pay.rs";
const PAY_TEXT: &str = "#[test]\nfn takes_visa() { assert!(pay()); }\n";

fn head() -> Sha {
    Sha("a1b2c3".into())
}

fn proposal(path: &str, name: &str) -> Proposal {
    Proposal {
        criterion: CriterionId::of(name),
        commit: head(),
        answer: Answer::Met,
        target: Some(Target::Test {
            path: path.into(),
            name: name.into(),
        }),
        dispute: None,
    }
}

fn whole(text: &str) -> Text {
    Text::Whole(text.into())
}

/// Reads all files that are wanted.
fn search(proposals: &[Proposal], files: &[(&str, Text)]) -> HeadTests {
    let paths: Vec<_> = files.iter().map(|(path, _)| (*path).into()).collect();
    let mut wanted = WantedFiles::new(&head(), proposals, &paths);
    for path in wanted.wanted() {
        let (_, text) = files.iter().find(|(it, _)| *it == path).expect("a file");
        wanted.read(&path, text);
    }
    assert_eq!(wanted.wanted(), [""; 0]);
    wanted.done()
}

fn unread(path: &str, name: &str) -> Unread {
    Unread {
        path: path.into(),
        name: name.into(),
        why: "nobody could read the file",
    }
}

/// What a run of this commit proves that names these tests as passed, without
/// their files.
fn prove(proposal: &Proposal, tests: HeadTests, passed: &[&str]) -> ProofState {
    let result = |name: &&str| TestResult {
        path: None,
        name: (*name).into(),
        case: None,
        end: TestEnd::Passed,
    };
    let run = TestRun {
        commit: head(),
        by: RunBy::Us,
        is_whole: true,
        results: passed.iter().map(result).collect(),
    };
    let facts = ProofFacts {
        head: head(),
        criteria: vec![proposal.criterion.clone()],
        tests: Some(tests),
        runs: vec![run],
        has_all_runs: true,
        changes: None,
        checks: None,
    };
    verify(proposal, &facts)
}

#[test]
fn a_test_in_a_file_of_the_head_can_be_a_proof() {
    let proposal = proposal(PAY, "takes_visa");
    let tests = search(
        std::slice::from_ref(&proposal),
        &[(PAY, whole(PAY_TEXT)), ("README.md", whole("takes_visa"))],
    );

    let test = HeadTest {
        path: PAY.into(),
        name: "takes_visa".into(),
        line: 2,
        is_skipped: false,
    };
    assert_eq!((&tests.commit, &tests.found), (&head(), &vec![test]));
    assert_eq!(tests.unread, []);
    let by = RunBy::Us;
    let where_seen = Seen::Test { line: 2, by };
    let state = prove(&proposal, tests, &["takes_visa"]);
    assert_eq!(state, ProofState::Holds { where_seen });
}

#[test]
fn what_the_files_say_decides_over_a_green_run() {
    let ignored = format!("#[ignore]\n{PAY_TEXT}");
    let cases = [
        ("fn takes_visa() {}", Why::NotThere),
        (ignored.as_str(), Why::Skipped),
        ("mod tests { case!(takes_visa); }", Why::NotRead),
        ("#[test]\nfn takes_visa() {", Why::NotRead),
    ];
    let proposal = proposal(PAY, "takes_visa");
    for (text, why) in cases {
        let tests = search(std::slice::from_ref(&proposal), &[(PAY, whole(text))]);
        let state = prove(&proposal, tests, &["takes_visa"]);
        assert_eq!(state, ProofState::Missing(why), "{text}");
    }
}

/// Most runs name no files, so the pass could be of the other one.
#[test]
fn a_test_with_the_same_name_in_any_file_is_a_doubt() {
    let proposal = proposal(PAY, "takes_visa");
    let others = [
        ("src/card.rs", whole(PAY_TEXT)),
        ("tests/card.rb", whole("def test_takes_visa")),
        ("src/card.rs", Text::TooLarge(String::new())),
    ];
    for other in others {
        let files = [(PAY, whole(PAY_TEXT)), other];
        let tests = search(std::slice::from_ref(&proposal), &files);
        let state = prove(&proposal, tests, &["takes_visa"]);
        assert_eq!(state, ProofState::Missing(Why::SeveralTests));
    }
}

/// A file that nobody read could have any test.
#[test]
fn a_file_that_was_never_given_is_unread() {
    let proposals = [proposal(PAY, "takes_visa"), proposal(PAY, "takes_amex")];
    let paths = [PAY.into(), "tests/card.rs".into(), "dist/a.js".into()];
    let mut wanted = WantedFiles::new(&head(), &proposals, &paths);
    assert_eq!(wanted.wanted(), ["dist/a.js", PAY, "tests/card.rs"]);
    wanted.read(PAY, &whole(PAY_TEXT));
    // Once more, or without being asked for, it says nothing.
    wanted.read(PAY, &whole(PAY_TEXT));
    wanted.read("src/other.rs", &whole(PAY_TEXT));

    let tests = wanted.done();
    assert_eq!(tests.found.len(), 1);
    let card = |name| unread("tests/card.rs", name);
    assert_eq!(tests.unread, [card("takes_amex"), card("takes_visa")]);
}

/// Its files aren't in this repository, but its tests can run with ours.
/// All files of a commit share one budget, in the order in which they are wanted.
#[test]
fn a_file_that_no_work_is_left_for_is_a_doubt() {
    let proposal = proposal(PAY, "takes_visa");
    let paths = [PAY.into(), "src/refund.rs".into()];
    let proposals = std::slice::from_ref(&proposal);
    let read = |left: usize| {
        let budget = Budget::of(left, usize::MAX);
        let mut wanted = WantedFiles::new(&head(), proposals, &paths).with_budget(budget);
        for path in wanted.wanted() {
            wanted.read(&path, &whole(PAY_TEXT));
        }
        wanted.done()
    };
    let mut seen: Vec<_> = (0..20)
        .map(|power| read(1 << power))
        .map(|tests| (tests.found.len(), tests.unread.len()))
        .collect();
    seen.dedup();
    assert_eq!(seen, [(0, 2), (1, 1), (2, 0)]);
    let state = prove(&proposal, read(1), &["takes_visa"]);
    assert_eq!(state, ProofState::Missing(Why::NotRead));
}

#[test]
fn a_submodule_may_have_every_test() {
    let proposals = [proposal(PAY, "takes_visa")];
    let mut wanted = WantedFiles::new(&head(), &proposals, &[]);
    wanted.read("vendor/card", &Text::Submodule("b2".into()));
    assert_eq!(wanted.done().unread, [unread("vendor/card", "takes_visa")]);
}

/// Whatever its ending says, somebody claims that it has a test.
#[test]
fn the_file_of_a_proposal_is_always_read() {
    let cases = [
        (
            "checks/pay.zig",
            whole("test \"takes visa\" {}"),
            Why::NotRead,
        ),
        ("checks/pay.zig", Text::NotText(String::new()), Why::NotRead),
        (
            "checks/pay.zig",
            whole("test \"takes amex\" {}"),
            Why::NotThere,
        ),
        ("dist/pay.js", Text::TooLarge(String::new()), Why::NotRead),
    ];
    for (path, text, why) in cases {
        let proposal = proposal(path, "takes visa");
        let tests = search(std::slice::from_ref(&proposal), &[(path, text)]);
        let state = prove(&proposal, tests, &["takes visa"]);
        assert_eq!(state, ProofState::Missing(why), "{path}");
    }
    // The commit doesn't have it.
    let proposal = proposal("src/made_up.rs", "takes_visa");
    let tests = search(std::slice::from_ref(&proposal), &[(PAY, whole(PAY_TEXT))]);
    let state = prove(&proposal, tests, &["takes_visa"]);
    assert_eq!(state, ProofState::Missing(Why::NotThere));
}

/// The run that passed can be of the other test, and most runs name no files.
#[test]
fn a_second_test_in_any_form_is_a_doubt() {
    let name = "takes visa";
    let proposal = proposal("a.test.js", name);
    let one = "it.skipIf(process.env.OLD)('takes visa', () => { expect(pay()).toBe(1); });";
    let others = [
        "for (const c of Object.keys({ visa: 1 })) it(`takes ${c}`, () => {});",
        "it.each(cards)('takes $name', () => {});",
        "it('takes visa', () => { if (!docker) return; expect(pay()).toBe(1); });",
        "test('b', async t => { await t.test('takes visa', () => {}); });",
        "Deno.test('takes visa', () => {});",
        "check('takes visa', () => {});",
        "it('takes \\x76isa', () => {});",
        "it('takes visa', () => {});",
    ];
    for other in others {
        let both = format!("{one}\n{other}");
        for files in [
            vec![("a.test.js", whole(one)), ("b.test.js", whole(other))],
            vec![("a.test.js", whole(&both))],
        ] {
            let tests = search(std::slice::from_ref(&proposal), &files);
            let state = prove(&proposal, tests, &[name]);
            let is_doubt = matches!(state, ProofState::Missing(Why::SeveralTests | Why::NotRead));
            assert!(is_doubt, "{state:?} for {other} in {} files", files.len());
        }
    }
    let tests = search(
        std::slice::from_ref(&proposal),
        &[("a.test.js", whole(one))],
    );
    let state = prove(&proposal, tests, &[name]);
    assert!(matches!(state, ProofState::Holds { .. }), "{state:?}");
}

#[test]
fn without_a_test_to_look_for_nothing_is_read() {
    let of_before = Proposal {
        commit: Sha("0f0f0f".into()),
        ..proposal(PAY, "takes_visa")
    };
    let line = Proposal {
        target: Some(Target::Change {
            path: PAY.into(),
            line: 7,
        }),
        ..proposal(PAY, "takes_visa")
    };
    let nothing = Proposal {
        target: None,
        ..line.clone()
    };
    let blank = proposal(PAY, " \u{200b}");
    for proposal in [of_before, line, nothing, blank] {
        let wanted = WantedFiles::new(&head(), &[proposal], &[PAY.into()]);
        assert_eq!(wanted.wanted(), [""; 0]);
        assert_eq!(wanted.done().unread, []);
    }
}
