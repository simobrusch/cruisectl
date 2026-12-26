//! A check that refuses the title of the pull request.

use super::support::*;
use crate::domain::checks::tests::check;
use crate::domain::work::*;
use crate::domain::{Check, CheckState};

fn of_run(name: &str, run: u64, attempt: u32) -> Check {
    Check {
        run: Some(run),
        attempt: Some(attempt),
        workflow_id: Some(1),
        ..check(name, CheckState::Failed)
    }
}

/// The title is refused in this attempt of a run, and there is another one to try.
fn refused(work: &Work, run: u64, attempt: u32) -> Facts {
    Facts {
        can_retitle: true,
        ..with_checks(work, vec![of_run("PR title", run, attempt)])
    }
}

/// The work after its only try.
fn retitled() -> Work {
    let work = checking(queued());
    let next = told(&work, refused(&work, 7, 1));
    assert_eq!(does(&next), Step::Retitle);
    send(&next.work, &well(&next.work)).work
}

#[test]
fn a_refused_title_is_repaired_without_a_round() {
    let work = retitled();
    assert_eq!((work.phase, work.round), (Phase::Checking, 0));
    assert_eq!(judge(&work, &facts(&work)), Verdict::Clean);
}

#[test]
fn a_title_that_is_refused_again_is_a_question() {
    let work = retitled();
    let asks = told(&work, refused(&work, 8, 1)).work;
    assert_eq!(need(&asks), &Need::CheckNeedsYou("PR title".into()));
    assert_eq!(asks.round, 0);

    // The user can answer as often as they like. There is still no second try.
    let again = wish(&asks, Wish::Go).work;
    let asks = told(&again, refused(&again, 9, 1)).work;
    assert_eq!(need(&asks), &Need::CheckNeedsYou("PR title".into()));
}

#[test]
fn a_title_that_we_can_not_repair_is_a_question_at_once() {
    let work = checking(queued());
    let facts = Facts {
        can_retitle: false,
        ..refused(&work, 7, 1)
    };
    let asks = told(&work, facts).work;
    assert_eq!(need(&asks), &Need::CheckNeedsYou("PR title".into()));
    assert!(!asks.counts.is_retitled);
}

/// A crash right after the save must not lead to a second try.
#[test]
fn the_try_is_used_up_before_anything_is_sent() {
    let work = checking(queued());
    let next = told(&work, refused(&work, 7, 1));
    assert!(next.work.counts.is_retitled);

    let saved = serde_json::to_string(&next.work).expect("write");
    let read = Work::read(&next.work.place(), &saved);
    assert_eq!(read, next.work);
}

/// Many workflows don't start when somebody changes a title.
#[test]
fn a_run_that_only_saw_the_old_title_starts_again() {
    let work = retitled();
    let next = told(&work, refused(&work, 7, 1));
    assert_eq!(looks(&next), Step::Rerun { run: 7, attempt: 1 });

    let started = send(&next.work, &finds(&next.work, Found::NotDone)).work;
    let work = send(&started, &well(&started)).work;
    let waits = told(&work, refused(&work, 7, 1)).work;
    let why = waits.wait.map(|wait| wait.why);
    assert_eq!(why, Some(Why::ChecksRunning), "it isn't there yet");

    let asks = told(&waits, refused(&waits, 7, 2)).work;
    assert_eq!(need(&asks), &Need::CheckNeedsYou("PR title".into()));
}

/// Then the user hears which check it is, and not that a run was started too often.
#[test]
fn a_run_that_was_started_too_often_does_not_hold_up_the_others() {
    let work = retitled();
    let refused_by = |last: u64| {
        let checks = [7, 8].into_iter().filter(|run| *run <= last);
        let checks = checks.map(|run| Check {
            workflow_id: Some(run),
            ..of_run("PR title", run, 1)
        });
        with_checks(&work, checks.collect())
    };
    let used_up = Reruns {
        run: 7,
        times: RERUNS,
        attempt: 0,
    };
    let refused = [7, 8].map(|run| Attempt { run, attempt: 1 });
    let work = Work {
        reruns: vec![used_up],
        refused: refused.into(),
        ..work.clone()
    };
    let again = Verdict::Rerun { run: 8, attempt: 1 };
    assert_eq!(judge(&work, &refused_by(8)), again);
    let asks = Verdict::Ask(Need::CheckNeedsYou("PR title".into()));
    assert_eq!(judge(&work, &refused_by(7)), asks);
}

#[test]
fn an_agent_never_hears_of_a_refused_title() {
    let work = checking(queued());
    let lint = of_run("lint", 3, 1);
    let mut both = refused(&work, 7, 1);
    both.evidence.checks.push(lint.clone());
    assert_eq!(judge(&work, &both), Verdict::Retitle);

    let work = retitled();
    let mut both = refused(&work, 7, 1);
    both.evidence.checks.push(Check {
        workflow_id: Some(2),
        ..lint
    });
    let Verdict::Fix(open) = judge(&work, &both) else {
        panic!("the other check has to be fixed");
    };
    assert_eq!(open.len(), 1);
    assert!(matches!(&open[0], Open::Check { name, .. } if name == "lint"));
}

/// Otherwise the round for another check would look like a standstill.
#[test]
fn a_refused_title_is_no_standstill() {
    let refusing = |work: &Work, other: &str| {
        let mut facts = failing(work, other, other);
        let title = of_run("PR title", 7, 1);
        facts.evidence.checks.push(title);
        facts.errors.push(FirstError {
            check: "PR title".into(),
            text: "Use another title".into(),
        });
        facts
    };
    let work = checking(queued());
    let fixed = checking(told(&work, refusing(&work, "lint")).work);
    assert_eq!(fixed.round, 1);
    let next = told(&fixed, refusing(&fixed, "test")).work;
    assert_eq!((next.phase, next.round), (Phase::Doing(Step::Fix), 2));
}

/// Everything else can still be running.
#[test]
fn a_title_is_repaired_only_once_all_checks_have_ended() {
    let work = checking(queued());
    let mut facts = refused(&work, 7, 1);
    facts.evidence.checks.push(Check {
        workflow_id: Some(2),
        ..check("test", CheckState::Running)
    });
    assert_eq!(judge(&work, &facts), Verdict::Wait(Why::ChecksRunning));
}

#[test]
fn a_check_is_about_the_title_by_its_name() {
    let work = checking(queued());
    let is_about = |name: &str, workflow: Option<&str>| {
        let check = Check {
            workflow: workflow.map(Into::into),
            ..of_run(name, 7, 1)
        };
        let facts = Facts {
            can_retitle: true,
            ..with_checks(&work, vec![check])
        };
        judge(&work, &facts) == Verdict::Retitle
    };
    for name in [
        "PR title",
        "Validate PR title",
        "pr-title",
        "PRTitle",
        "Check pull request title",
        "title",
        "lint-title",
        "Semantic Pull Request",
        "semantic-pr",
        "Conventional commit title",
    ] {
        assert!(is_about(name, None), "{name}");
    }
    assert!(is_about("main", Some("PR title")));
    for name in [
        "test",
        "Page titles",
        "test title bar",
        "entitlements of a PR",
        "semantic release",
        "Lint PR",
        "commitlint",
        "",
    ] {
        assert!(!is_about(name, Some("CI")), "{name}");
    }
}

#[test]
fn a_check_is_about_the_title_if_its_first_error_quotes_all_of_it() {
    let work = checking(queued());
    let is_about = |title: &str, error: &str| {
        let facts = Facts {
            can_retitle: true,
            title: title.into(),
            ..failing(&work, "main", error)
        };
        judge(&work, &facts) == Verdict::Retitle
    };
    let error = "No release type found in pull request title \"Pay by card\". Add a prefix";
    assert!(is_about("Pay by card", error));
    let broken = "Error: the title\n  \"Pay by  card\"\nis not allowed";
    assert!(is_about("Pay by card", broken));
    for (title, error) in [
        ("Pay by card or cash", error),
        // Something else can have this name too.
        (
            "Pay by card",
            "assertion failed: \"Pay by card\" is missing",
        ),
        (
            "Pay by card",
            "No release type found in the title \"Pay by cards\"",
        ),
        ("Pay by card", "The title \"No Pay by card\" is refused"),
        ("", "The title is refused\n\nLook at \"\""),
        // The word is only in our own title.
        ("Fix the title", "expected \"Fix the title\" on the page"),
    ] {
        assert!(!is_about(title, error), "{title}: {error}");
    }
}

/// The team reads it now, and nothing is changed without a word.
#[test]
fn a_title_that_people_read_is_not_changed() {
    let work = checking(queued());
    let work = wish(&work, Wish::Sent).work;
    let next = told(
        &work,
        Facts {
            pr: PrState::Ready,
            ..refused(&work, 7, 1)
        },
    );
    assert!(matches!(need(&next.work), Need::NotCleanWithTeam(_)));
}
