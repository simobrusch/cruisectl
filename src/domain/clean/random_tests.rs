//! Random evidence against the definition of "clean", written down a second
//! time and as simply as possible.

use fastrand::Rng;

use super::tests::{proven, remark};
use super::*;
use crate::domain::checks::tests::{check, required};
use crate::domain::fixtures::at;
use crate::domain::{CheckState, newest};

const SEED: u64 = 0x5eed;
const ROUNDS: usize = 20_000;

/// One of the good ones in most cases, or else one of all.
fn mostly<T: Clone>(random: &mut Rng, good: &[T], all: &[T]) -> T {
    let from = if random.u8(..10) < 9 { good } else { all };
    from[random.usize(..from.len())].clone()
}

fn random_check(random: &mut Rng) -> Check {
    use CheckState::*;
    let good = [Passed, Passed, Skipped, Neutral];
    let all = [
        Waiting,
        Running,
        Failed,
        TimedOut,
        Cancelled,
        ActionRequired,
        StartupFailure,
        Stale,
        AwaitingApproval,
        Other,
    ];
    let names = ["build", "test", "lint"];
    let needs = [Need::Required, Need::Optional];
    Check {
        need: mostly(random, &needs, &[Need::Unknown]),
        app: mostly(random, &[Some(1)], &[Some(2), None]),
        workflow_id: mostly(random, &[Some(1)], &[Some(2), None]),
        pr: mostly(random, &[Some(1)], &[Some(2), None]),
        at: mostly(random, &[Some(at(1)), Some(at(2)), Some(at(3))], &[None]),
        run: mostly(random, &[Some(1), Some(2)], &[None]),
        attempt: mostly(random, &[Some(1), Some(2)], &[None]),
        job: Some(random.u64(..3)),
        ..check(
            names[random.usize(..names.len())],
            mostly(random, &good, &all),
        )
    }
}

fn random_run(random: &mut Rng) -> Check {
    Check {
        name: "ci".into(),
        job: None,
        ..random_check(random)
    }
}

fn fixed(in_branch: Option<bool>) -> Answered {
    let commit = Sha("d4e5f6".into());
    Answered::Fixed { commit, in_branch }
}

fn random_evidence(random: &mut Rng) -> Evidence {
    let answers = [
        None,
        Some(Answered::Seen),
        Some(Answered::Rejected(String::new())),
        Some(fixed(Some(false))),
        Some(fixed(None)),
    ];
    let settled = [
        Some(Answered::Resolved),
        Some(Answered::Rejected("no".into())),
        Some(fixed(Some(true))),
    ];
    let remarks = random.usize(..3);
    let checks = random.usize(..5);
    let gaps = [
        vec![Gap::ChecksNotReadable],
        vec![Gap::StillRunning("e2e".into())],
    ];
    let of_app = |app| Required {
        app: Some(app),
        ..required("build")
    };
    let demands = [Vec::new(), vec![required("build")], vec![of_app(1)]];
    let odd_demands = [vec![required("deploy")], vec![of_app(2)]];
    let runs = random.usize(..3);
    let runs = (0..runs).map(|_| random_run(random)).collect();
    Evidence {
        checks: (0..checks).map(|_| random_check(random)).collect(),
        runs: mostly(random, &[Some(runs)], &[None]),
        required: mostly(random, &demands, &odd_demands),
        ai_remarks: (0..remarks)
            .map(|id| remark(&id.to_string(), mostly(random, &settled, &answers)))
            .collect(),
        conflict: mostly(random, &[Some(false)], &[Some(true), None]),
        changed_checks: mostly(random, &[Vec::new()], &[vec!["ci.yml".into()]]),
        gaps: mostly(random, &[Vec::new()], &gaps),
        ..proven()
    }
}

/// Whether nothing at all speaks against "clean".
fn is_proven(e: &Evidence) -> bool {
    use CheckState::*;
    let checks = newest(e.checks.clone());
    let is = |check: &Check, states: &[CheckState]| states.contains(&check.state);
    let has = |c: &Check, r: &Required| c.name == r.name && (r.app.is_none() || r.app == c.app);
    let is_answered = |remark: &AiRemark| match &remark.answer {
        Some(Answered::Rejected(why)) => !why.is_empty(),
        answer => *answer == Some(Answered::Resolved) || *answer == Some(fixed(Some(true))),
    };
    checks.iter().all(|c| is(c, &[Passed, Skipped, Neutral]))
        && checks.iter().any(|c| is(c, &[Passed]))
        && checks.iter().all(|c| c.need != Need::Unknown)
        && e.required.iter().all(|r| checks.iter().any(|c| has(c, r)))
        && e.runs.as_ref().is_some_and(|runs| {
            let runs = newest(runs.clone());
            runs.iter().all(|run| is(run, &[Passed, Skipped, Neutral]))
        })
        && e.ai_remarks.iter().all(is_answered)
        && e.conflict == Some(false)
        && e.changed_checks.is_empty()
        && e.gaps.is_empty()
}

/// Whether the list has a newer check that is surely the same one: a later
/// attempt, or a later run that didn't start before it.
fn is_replaced(old: &Check, checks: &[Check]) -> bool {
    let is_same = |new: &Check| {
        (&new.name, new.app, new.workflow_id) == (&old.name, old.app, old.workflow_id)
    };
    let is_rerun = |new: &Check| new.run == old.run && new.attempt > old.attempt;
    let is_first = old.attempt == Some(1);
    let is_later = |new: &Check| {
        let is_cancelled = is_first && old.state == CheckState::Cancelled;
        new.at > old.at || is_first && new.at == old.at || is_cancelled
    };
    let is_later_run = |new: &Check| new.run > old.run && is_later(new) && new.pr == old.pr;
    let mut newer = checks.iter().filter(|new| is_same(new));
    old.app.is_some() && newer.any(|new| is_rerun(new) || is_later_run(new))
}

#[test]
fn clean_never_has_a_gap_or_a_flaw() {
    let mut random = Rng::with_seed(SEED);
    let mut clean = 0;
    for _ in 0..ROUNDS {
        let e = random_evidence(&mut random);
        let answer = cleanliness(&e);

        let is_clean = matches!(answer, Cleanliness::Clean(_));
        assert_eq!(is_clean, is_proven(&e), "{e:?}");
        match answer {
            Cleanliness::Clean(_) => {
                clean += 1;
                let failed = |check: &&Check| check.state.outcome() == Outcome::Failed;
                let mut failed = e.checks.iter().filter(failed);
                assert!(failed.all(|old| is_replaced(old, &e.checks)), "{e:?}");
            }
            Cleanliness::NotClean { flaws, .. } => assert!(!flaws.is_empty(), "{e:?}"),
            Cleanliness::Unknown(gaps) => assert!(!gaps.is_empty(), "{e:?}"),
        }
    }
    // Both kinds have to occur, or this test shows nothing.
    assert!((ROUNDS / 40..ROUNDS / 2).contains(&clean), "{clean}");
}

#[test]
fn the_order_of_the_facts_changes_nothing() {
    let mut random = Rng::with_seed(SEED);
    for _ in 0..ROUNDS {
        let e = random_evidence(&mut random);
        let mut mixed = e.clone();
        random.shuffle(&mut mixed.checks);
        random.shuffle(&mut mixed.ai_remarks);

        assert_eq!(cleanliness(&mixed), cleanliness(&e), "{e:?}");
    }
}

/// From the best to the worst answer.
fn badness(answer: &Cleanliness) -> u8 {
    match answer {
        Cleanliness::Clean(_) => 0,
        Cleanliness::Unknown(_) => 1,
        Cleanliness::NotClean { .. } => 2,
    }
}

#[test]
fn a_failed_check_of_an_unknown_origin_never_makes_the_answer_better() {
    let mut random = Rng::with_seed(SEED);
    for _ in 0..ROUNDS {
        let e = random_evidence(&mut random);
        let failed = Check {
            state: CheckState::Failed,
            app: None,
            job: None,
            ..random_check(&mut random)
        };
        let checks = [e.checks.clone(), vec![failed.clone()]].concat();
        let worse = cleanliness(&Evidence {
            checks,
            ..e.clone()
        });

        assert!(badness(&worse) >= badness(&cleanliness(&e)), "{e:?}");
        let Cleanliness::NotClean { flaws, .. } = worse else {
            panic!("{failed:?} is hidden in {e:?}");
        };
        assert!(flaws.contains(&Flaw::CheckFailed(failed.name)), "{e:?}");
    }
}
