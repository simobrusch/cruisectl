use super::*;
use crate::domain::fixtures::{at, pr_id};
use crate::domain::{Finding, Source};

fn talk(number: u32) -> Subject {
    Subject::Talk(pr_id(number))
}

fn content(is_cut: bool) -> Box<Content> {
    Box::new(Content::Talk(Talk {
        threads: Vec::new(),
        has_pending_review: false,
        is_cut,
        is_refused: false,
    }))
}

#[test]
fn an_open_view_asks_again_after_a_while_and_only_once() {
    let mut looks = Looks::default();
    assert_eq!(looks.due(vec![talk(1)], at(100)), Some(talk(1)));

    looks.ask(1, talk(1), at(100));
    assert_eq!(looks.due(vec![talk(1)], at(500)), None);
    // Another view needn't wait for it.
    assert_eq!(looks.due(vec![talk(2)], at(101)), Some(talk(2)));

    assert!(looks.answer(1, Ok(content(false))));
    assert_eq!(looks.due(vec![talk(1)], at(119)), None);
    assert_eq!(looks.due(vec![talk(1)], at(120)), Some(talk(1)));
    assert_eq!(looks.due(vec![talk(1)], at(99)), Some(talk(1)));
}

#[test]
fn what_was_changed_is_read_again_at_once() {
    let mut looks = Looks::default();
    looks.ask(1, talk(1), at(100));
    looks.answer(1, Ok(content(false)));
    looks.read_again(&talk(1));
    assert_eq!(looks.due(vec![talk(1)], at(101)), Some(talk(1)));

    // An answer that was on its way before the change is too old.
    looks.ask(2, talk(1), at(101));
    looks.read_again(&talk(2));
    assert_eq!(looks.due(vec![talk(1)], at(102)), None);
    looks.read_again(&talk(1));
    assert!(!looks.answer(2, Ok(content(true))));
    assert_eq!(looks.due(vec![talk(1)], at(102)), Some(talk(1)));
    assert!(looks.talk(&pr_id(1)).is_some_and(|talk| !talk.is_cut));
}

#[test]
fn the_failure_of_an_attempt_is_read_once() {
    let failure = Subject::Failure {
        repo: "shop/pay".into(),
        run: 1,
        attempt: 1,
    };
    let mut looks = Looks::default();
    looks.ask(1, failure.clone(), at(100));
    assert!(looks.answer(1, Err("You're offline.".into())));
    assert_eq!(
        looks.due(vec![failure.clone()], at(120)),
        Some(failure.clone())
    );

    looks.ask(2, failure.clone(), at(120));
    assert!(looks.answer(2, Ok(Box::new(Content::Failure(without_log(NoLog::Gone))))));
    assert_eq!(looks.due(vec![failure], at(9000)), None);
}

/// A failure whose only job has no log for this reason.
fn without_log(missing: NoLog) -> Failure {
    let log = Log {
        missing: Some(missing),
        ..Log::default()
    };
    let job = FailedJob {
        id: 1,
        name: "unit tests".into(),
        step: None,
        finding: None,
        lacks_notes: false,
        log,
    };
    Failure {
        jobs: vec![job],
        is_workflow_broken: false,
        is_running: false,
        missing: None,
    }
}

#[test]
fn a_log_that_may_still_come_is_read_again() {
    for (missing, is_due) in [
        (NoLog::Failed, true),
        (NoLog::StillRunning, true),
        (NoLog::Gone, false),
        (NoLog::TooLarge, false),
        // Somebody can give the right to it.
        (NoLog::Refused("No right.".into()), true),
    ] {
        let at_run = Subject::Failure {
            repo: "shop/pay".into(),
            run: 1,
            attempt: 1,
        };
        let mut looks = Looks::default();
        looks.ask(1, at_run.clone(), at(100));
        looks.answer(
            1,
            Ok(Box::new(Content::Failure(without_log(missing.clone())))),
        );

        let due = looks.due(vec![at_run], at(120));

        assert_eq!(due.is_some(), is_due, "{missing:?}");
    }
}

#[test]
fn every_missing_log_is_told() {
    for (missing, text) in [
        (NoLog::Gone, "The log of unit tests is no longer available."),
        (
            NoLog::StillRunning,
            "unit tests still runs, so its log is not complete yet.",
        ),
        (
            NoLog::TooLarge,
            "The log of unit tests is too large to read all of it. Open it on GitHub.",
        ),
        (
            NoLog::Failed,
            "The log of unit tests could not be read. cruisectl tries it again.",
        ),
        (
            NoLog::Refused("GitHub doesn't let your login do this: x".into()),
            "The log of unit tests can't be read. GitHub doesn't let your login do this: x",
        ),
    ] {
        let reasons = reasons(&without_log(missing));
        assert_eq!(reasons.len(), 1);
        assert_eq!(reasons[0].notes, [text]);
    }
}

#[test]
fn a_guess_says_that_it_is_one() {
    for (is_sure, title) in [
        (true, "Why unit tests failed"),
        (false, "Probably why unit tests failed"),
    ] {
        let mut failure = without_log(NoLog::Gone);
        failure.jobs[0].log.missing = None;
        failure.jobs[0].finding = Some(Finding {
            text: vec!["expected 3".into()],
            place: Some(FilePlace {
                path: "src/pay.rs".into(),
                line: Some(7),
            }),
            from: Source::Annotation,
            is_sure,
        });

        let expected = Reason {
            title: title.into(),
            place: Some("src/pay.rs:7".into()),
            lines: vec!["expected 3".into()],
            before: None,
            notes: Vec::new(),
        };
        assert_eq!(reasons(&failure), [expected]);
    }
}

/// Nobody read more than the first few.
#[test]
fn a_job_that_nobody_looked_at_has_no_reason() {
    let mut failure = without_log(NoLog::Gone);
    failure.jobs[0].log.missing = None;

    assert_eq!(reasons(&failure), []);
}

#[test]
fn a_broken_workflow_file_is_named_as_the_reason() {
    let without_jobs = |is_workflow_broken| Failure {
        jobs: Vec::new(),
        is_workflow_broken,
        is_running: false,
        missing: None,
    };

    for (is_broken, text) in [
        (true, "The workflow file is broken, so no job could start."),
        (false, "GitHub names no job that failed."),
    ] {
        assert_eq!(reasons(&without_jobs(is_broken))[0].lines, [text]);
    }
}

#[test]
fn a_log_is_read_again_only_if_it_grows() {
    for (missing, is_due) in [
        (None, false),
        (Some(NoLog::Gone), false),
        (Some(NoLog::TooLarge), false),
        (Some(NoLog::StillRunning), true),
        (Some(NoLog::Failed), true),
    ] {
        let mut looks = Looks::default();
        looks.ask(1, log(9), at(100));
        let content = Log {
            missing: missing.clone(),
            ..Log::default()
        };
        looks.answer(1, Ok(Box::new(Content::Log(content))));

        let due = looks.due(vec![log(9)], at(120));

        assert_eq!(due.is_some(), is_due, "{missing:?}");
    }
}

/// Each of them can take megabytes.
#[test]
fn only_the_newest_logs_are_kept() {
    let mut looks = Looks::default();
    looks.ask(1, talk(1), at(100));
    looks.answer(1, Ok(content(false)));
    for job in 1..=4 {
        looks.ask(1 + job, log(job), at(100));
        looks.answer(1 + job, Ok(Box::new(Content::Log(Log::default()))));
    }

    let kept: Vec<_> = (1..=4).map(|job| looks.log(&log(job)).is_some()).collect();

    assert_eq!(kept, [false, true, true, true]);
    assert!(looks.read_at(&talk(1)).is_some());
}

fn log(job: u64) -> Subject {
    Subject::Log {
        repo: "shop/pay".into(),
        run: 1,
        job,
        step: None,
    }
}

#[test]
fn an_answer_to_an_older_question_does_not_count() {
    let mut looks = Looks::default();
    looks.ask(1, talk(1), at(100));
    looks.ask(2, talk(2), at(100));

    assert!(!looks.answer(1, Ok(content(false))));
    assert!(looks.answer(2, Ok(content(false))));

    assert_eq!(looks.talk(&pr_id(1)), None);
    assert!(looks.talk(&pr_id(2)).is_some());
    assert!(!looks.answer(2, Ok(content(true))), "it was answered");
}

#[test]
fn the_last_text_stays_after_a_failure_and_says_its_age() {
    let mut looks = Looks::default();
    let state = |looks: &Looks| {
        let state = looks.state(&talk(1), at(400), Theme::default());
        state.map(|(text, _)| text)
    };
    assert_eq!(state(&looks).as_deref(), Some("Loading..."));

    looks.ask(1, talk(1), at(100));
    looks.answer(1, Err("You're offline.".into()));
    assert_eq!(state(&looks).as_deref(), Some("! You're offline."));

    looks.ask(2, talk(1), at(100));
    assert!(looks.answer(2, Ok(content(false))));
    assert_eq!(state(&looks), None);

    looks.ask(3, talk(1), at(130));
    assert!(!looks.answer(3, Ok(content(false))), "nothing is new");
    looks.ask(4, talk(1), at(160));
    assert!(looks.answer(4, Err("You're offline.".into())));
    let text = "! This is from 4m ago. You're offline.";
    assert_eq!(state(&looks).as_deref(), Some(text));
    assert!(looks.talk(&pr_id(1)).is_some());
}

#[test]
fn a_lost_question_is_asked_again() {
    let mut looks = Looks::default();
    looks.ask(1, talk(1), at(100));

    looks.forget_question();

    assert_eq!(looks.due(vec![talk(1)], at(101)), Some(talk(1)));
    assert!(!looks.answer(1, Ok(content(false))));
}

#[test]
fn only_the_last_answers_are_kept() {
    let mut looks = Looks::default();
    for number in 1..=30 {
        looks.ask(number.into(), talk(number), at(100));
        looks.answer(number.into(), Ok(content(false)));
    }

    assert_eq!(looks.known.len(), KEPT);
    assert!(looks.talk(&pr_id(30)).is_some());
    assert!(looks.talk(&pr_id(1)).is_none());
}
