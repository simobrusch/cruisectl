//! A deed that follows another one, and deeds that GitHub takes its time for.

use super::*;
use crate::domain::MadeItem;

pub(super) fn delete_branch(pr: &Pr) -> Deed {
    Deed::DeleteBranch {
        pr: pr.id.clone(),
        branch: pr.branch.clone(),
        head: pr.head.clone(),
    }
}

/// A merge, and the end of its branch.
pub(super) fn merge_and_delete(pr: &Pr) -> Errand {
    Errand {
        deed: merge(pr),
        then: Some(delete_branch(pr)),
        text: None,
        start: None,
    }
}

pub(super) fn merged() -> Made {
    Made::Merged(Sha("c".repeat(40)))
}

/// The text, and whether all of it was done.
fn of_made(outcome: ActionOutcome) -> (String, bool) {
    match outcome {
        ActionOutcome::Made { text, is_whole, .. } => (text, is_whole),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn one_question_names_both_and_the_second_goes_after_the_first() {
    let w = World::new().await;
    let pr = w.pr();
    let errand = merge_and_delete(&pr);
    w.hands.answer(Ok(merged()));

    let asked = w.order(1, &errand, &Consent::None).await;
    let NeedsConfirmation(question) = asked else {
        panic!("{asked:?}");
    };
    assert!(question.contains("Merge "), "{question}");
    let second = format!("After that: Delete the branch \"{}\"", pr.branch);
    assert!(question.contains(&second), "{question}");

    let (text, is_whole) = of_made(w.order(1, &errand, &YES).await);

    assert!(is_whole, "{text}");
    assert!(text.contains("Merged ") && text.contains("Deleted the branch"));
    assert_eq!(w.hands.deeds(), [errand.deed, delete_branch(&pr)]);
    let whats: Vec<String> = w.t.now().log.iter().map(|line| line.what.clone()).collect();
    let first = format!("GitHub: delete the branch {}", pr.branch);
    assert_eq!(whats, [first, "GitHub: merge".into()]);
}

#[tokio::test(start_paused = true)]
async fn if_the_second_fails_the_user_hears_both() {
    let w = World::new().await;
    let errand = merge_and_delete(&w.pr());
    w.hands.answer(Ok(merged()));
    w.hands
        .answer(Err(PortError::Refused("The branch is protected.".into())));

    let (text, is_whole) = of_made(w.agree_to(1, &errand).await);

    assert!(!is_whole);
    assert!(text.starts_with("Merged "), "{text}");
    assert!(text.contains("didn't work"), "{text}");
    assert!(text.ends_with("The branch is protected."), "{text}");
    assert_eq!(
        w.last_line().result,
        "Nothing was changed. The branch is protected."
    );

    w.hands.answer(Ok(merged()));
    w.hands.answer(Err(lost()));
    w.t.engine.saved().await;
    w.wait_minutes(11);
    let w = w.after_a_crash().await;
    let (text, is_whole) = of_made(w.agree_to(2, &errand).await);
    assert!(!is_whole);
    assert!(text.starts_with("Merged "), "{text}");
    assert!(text.contains("nobody knows whether"), "{text}");
    assert_eq!(w.t.now().doubts.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn nothing_follows_unless_the_first_is_surely_made() {
    for made in [Made::Queued, Made::Pending(None)] {
        let w = World::new().await;
        let errand = merge_and_delete(&w.pr());
        w.hands.answer(Ok(made.clone()));

        let outcome = w.agree_to(1, &errand).await;

        let (ActionOutcome::Made { text, .. } | ActionOutcome::Taken { text, .. }) = outcome else {
            panic!("{outcome:?}");
        };
        assert!(text.contains("wasn't sent"), "{made:?}: {text}");
        assert_eq!(w.hands.deeds(), [errand.deed]);
    }

    let w = World::new().await;
    let errand = merge_and_delete(&w.pr());
    w.hands.answer(Err(PortError::Refused("No.".into())));
    assert_eq!(
        text(w.agree_to(1, &errand).await),
        "Nothing was changed. No."
    );
    w.hands.answer(Err(lost()));
    let unclear = w.agree_to(2, &errand).await;
    assert!(matches!(unclear, NeedsConfirmation(_)), "{unclear:?}");
    assert_eq!(w.hands.deeds().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn only_what_belongs_together_can_follow() {
    let w = World::new().await;
    let pr = w.pr();
    let wrong = [
        (comment(&pr.id), merge(&pr)),
        (merge(&pr), comment(&pr.id)),
        (delete_branch(&pr), merge(&pr)),
    ];
    for (deed, then) in wrong {
        let errand = Errand {
            deed,
            then: Some(then),
            text: None,
            start: None,
        };
        let text = text(w.order(1, &errand, &Consent::None).await);
        assert!(text.starts_with("Nothing was changed. "), "{text}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_stop_between_the_two_says_what_was_done() {
    let w = World::new().await;
    let errand = merge_and_delete(&w.pr());
    w.hands.answer(Ok(merged()));
    w.hands.take_seconds(5);
    w.order(1, &errand, &Consent::None).await;
    let (engine, client, me) = (w.t.engine.clone(), w.t.me, w.login());
    let errand = errand.clone();
    let doing = async move { engine.do_deed(client, 1, Some(&me), errand, &YES).await };
    let task = tokio::spawn(doing);
    wait_ms(6_000).await;
    assert_eq!(w.hands.deeds().len(), 2);

    w.t.engine.give_up_running();

    let (text, is_whole) = of_made(task.await.expect("no panic"));
    assert!(!is_whole);
    assert!(text.starts_with("Merged "), "{text}");
    assert!(text.contains("nobody knows whether"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn a_merge_is_looked_for_for_two_minutes() {
    let w = World::new().await;
    let start = Instant::now();
    w.hands.answer(Ok(Made::Pending(Some("merge-7".into()))));

    let outcome = w.agree(1, &merge(&w.pr())).await;

    assert!(
        matches!(outcome, ActionOutcome::Taken { .. }),
        "{outcome:?}"
    );
    let looks = w.hands.looks.lock().expect("lock").clone();
    let after: Vec<u64> = looks.iter().map(|at| (*at - start).as_secs()).collect();
    // After that, each fetch looks once.
    assert_eq!(after[..7], [2, 5, 15, 30, 60, 90, 120]);
    let told = w.hands.told.lock().expect("lock").clone();
    assert!(told.iter().all(|sent| sent.id == Some("merge-7".into())));
}

#[tokio::test(start_paused = true)]
async fn a_late_merge_is_found_with_a_later_fetch() {
    let w = World::new().await;
    let deed = merge(&w.pr());
    w.hands.answer(Ok(Made::Pending(Some("merge-7".into()))));
    w.agree(1, &deed).await;
    assert!(w.t.now().doubts[0].is_taken);
    let twin = w.say(2, &deed, &Consent::None).await;
    assert!(matches!(twin, NeedsConfirmation(_)), "{twin:?}");
    w.t.engine.saved().await;
    // Also by the next engine, which doesn't have the texts any more.
    let w = w.after_a_crash().await;
    w.hands.find(Ok(Found::Made(merged())));

    w.t.engine.sync().await;
    wait_ms(1).await;

    assert!(w.t.now().doubts.is_empty());
    let line = w.last_line();
    assert_eq!(
        (line.what.as_str(), line.result.as_str()),
        ("GitHub: merge", "ok")
    );
    let last = w.hands.told.lock().expect("lock").last().cloned();
    assert_eq!(last.expect("a look").id, Some("merge-7".into()));
    assert_eq!(w.hands.deeds().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn what_is_still_pending_is_not_sent_again() {
    let w = World::new().await;
    let deed = merge(&w.pr());
    w.hands.answer(Ok(Made::Pending(None)));
    w.agree(1, &deed).await;
    w.hands.find(Ok(Found::Made(Made::Pending(None))));

    let outcome = w.say(2, &deed, &Consent::None).await;

    assert!(
        matches!(outcome, ActionOutcome::Taken { .. }),
        "{outcome:?}"
    );
    assert_eq!(w.hands.deeds().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn what_was_made_can_be_opened() {
    let w = World::new().await;
    let pr = w.pr().id;
    let start = Deed::Start {
        repo: pr.repo.clone(),
        workflow: 3,
        branch: "main".into(),
        inputs: Vec::new(),
    };
    let run = MadeItem::Run {
        repo: pr.repo.clone(),
        id: 77,
    };
    let remark = crate::domain::RemarkId("IC_9".into());
    let written = MadeItem::Comment {
        pr: pr.clone(),
        id: remark.clone(),
    };
    let cases = [
        (start, Made::Started(Some(77)), run),
        (comment(&pr), Made::Commented(remark), written),
    ];
    for ((deed, made, expected), number) in cases.into_iter().zip(1..) {
        w.hands.answer(Ok(made));
        let outcome = w.agree(number, &deed).await;
        let ActionOutcome::Made { item, .. } = &outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(*item, Some(expected));
    }
}

#[tokio::test(start_paused = true)]
async fn only_a_cancel_that_did_not_work_can_be_forced() {
    let w = World::new().await;
    let now = w.t.now();
    let going = now
        .runs
        .iter()
        .find(|run| run.state == crate::domain::RunState::Running);
    let run = going.expect("one in the demo").clone();
    let cancel = |force| Deed::Cancel {
        repo: run.repo.clone(),
        run: run.id,
        attempt: run.attempt,
        force,
    };
    let refused = text(w.say(1, &cancel(true), &Consent::None).await);
    assert!(
        refused.contains("Cancel it the usual way first"),
        "{refused}"
    );
    w.agree(2, &cancel(false)).await;
    let refused = text(w.say(3, &cancel(true), &Consent::None).await);
    assert!(
        refused.contains("Cancel it the usual way first"),
        "{refused}"
    );
    w.t.engine.saved().await;
    w.wait_minutes(2);
    let w = w.after_a_crash().await;

    let question = w.ask(4, &cancel(true)).await;

    assert!(question.starts_with("Force "), "{question}");
}

#[tokio::test(start_paused = true)]
async fn only_the_branch_of_a_merged_pull_request_can_be_deleted() {
    let w = World::new().await;
    let pr = w.pr();
    let ask = |deed: Deed| {
        let w = &w;
        async move { w.say(1, &deed, &Consent::None).await }
    };
    let open = text(ask(delete_branch(&pr)).await);
    assert!(open.contains("isn't merged"), "{open}");

    let id = pr.id.clone();
    let merged = |data: &mut GitHubData| {
        for pr in data.prs.iter_mut().filter(|pr| pr.id == id) {
            pr.state = PrState::Merged(Timestamp::now());
        }
    };
    w.tell(merged).await;
    w.t.engine.sync().await;
    let of = |branch: &str, head: &Sha| Deed::DeleteBranch {
        pr: pr.id.clone(),
        branch: branch.into(),
        head: head.clone(),
    };
    let default = w.t.now().repos[0].default_branch.clone().expect("known");
    for wrong in [
        of("feat/another", &pr.head),
        of(&default, &pr.head),
        of(&pr.branch, &Sha("d".repeat(40))),
    ] {
        let text = text(ask(wrong).await);
        assert!(text.starts_with("Nothing was changed. "), "{text}");
    }
    let asked = ask(delete_branch(&pr)).await;
    assert!(matches!(asked, NeedsConfirmation(_)), "{asked:?}");
}

/// A release can go from it into another branch.
#[tokio::test(start_paused = true)]
async fn the_default_branch_is_never_deleted() {
    let w = World::new().await;
    let Pr { id, .. } = w.pr();
    let known =
        w.t.now()
            .repos
            .iter()
            .find(|repo| repo.id == id.repo)
            .cloned();
    let default = known.and_then(|repo| repo.default_branch).expect("known");
    let deed = delete_branch(&Pr {
        branch: default.clone(),
        ..w.pr()
    });
    let from_default = |is_known: bool| {
        let (id, default) = (id.clone(), default.clone());
        move |data: &mut GitHubData| {
            for repo in data.repos.iter_mut().filter(|repo| repo.id == id.repo) {
                repo.default_branch = is_known.then(|| default.clone());
            }
            for pr in data.prs.iter_mut().filter(|pr| pr.id == id) {
                pr.state = PrState::Merged(Timestamp::now());
                pr.branch.clone_from(&default);
            }
        }
    };
    let expected = [
        (true, "This is the default branch"),
        (false, "Nobody knows which branch"),
    ];
    for (is_known, why) in expected {
        w.tell(from_default(is_known)).await;
        w.t.engine.sync().await;

        let refused = text(w.say(1, &deed, &Consent::None).await);

        assert!(refused.contains(why), "{refused}");
    }
}
