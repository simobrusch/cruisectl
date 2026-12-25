use super::*;
use crate::domain::fixtures::{at, pr_id};
use crate::domain::{Finding, Log, Source};

fn talk(number: u32) -> Subject {
    Subject::Talk(pr_id(number))
}

fn content(is_cut: bool) -> Box<Content> {
    Box::new(Content::Talk(Talk {
        threads: Vec::new(),
        has_pending_review: false,
        is_cut,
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
        log,
    };
    Failure {
        jobs: vec![job],
        is_workflow_broken: false,
        is_running: false,
    }
}

#[test]
fn a_log_that_may_still_come_is_read_again() {
    for (missing, is_due) in [
        (NoLog::Failed, true),
        (NoLog::StillRunning, true),
        (NoLog::Gone, false),
        (NoLog::TooLarge, false),
    ] {
        let at_run = Subject::Failure {
            repo: "shop/pay".into(),
            run: 1,
            attempt: 1,
        };
        let mut looks = Looks::default();
        looks.ask(1, at_run.clone(), at(100));
        looks.answer(1, Ok(Box::new(Content::Failure(without_log(missing)))));

        let due = looks.due(vec![at_run], at(120));

        assert_eq!(due.is_some(), is_due, "{missing:?}");
    }
}

#[test]
fn every_missing_log_and_every_guess_is_told() {
    for (missing, text) in [
        (NoLog::Gone, "GitHub has deleted the log of unit tests."),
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
    ] {
        assert_eq!(notes_of(&without_log(missing)), [text]);
    }

    let guess = |is_sure| {
        let mut failure = without_log(NoLog::Gone);
        failure.jobs[0].log.missing = None;
        failure.jobs[0].finding = Some(Finding {
            text: vec!["expected 3".into()],
            place: None,
            from: Source::Annotation,
            is_sure,
        });
        failure
    };
    let text = "This may not be why unit tests failed.";
    assert_eq!(notes_of(&guess(false)), [text]);
    assert_eq!(notes_of(&guess(true)), [""; 0]);
    assert_eq!(lines_of(&guess(false)), ["expected 3"]);
}

#[test]
fn a_broken_workflow_file_is_named_as_the_reason() {
    let broken = Failure {
        jobs: Vec::new(),
        is_workflow_broken: true,
        is_running: false,
    };

    let text = "The workflow file is broken, so no job could start.";
    assert_eq!(lines_of(&broken), [text]);
    assert_eq!(notes_of(&broken), [""; 0]);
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
