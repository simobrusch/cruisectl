//! What becomes of a deed after it was sent.

use super::*;
use crate::domain::{MadeItem, PartHash};

#[tokio::test(start_paused = true)]
async fn a_lost_answer_is_looked_up_not_repeated() {
    let w = World::new().await;
    let (pr, start) = (w.pr(), Instant::now());
    w.hands.answer(Err(lost()));
    w.hands.find(Ok(Found::NotMade(None)));
    w.hands.find(Err(PortError::Offline));
    w.hands.find(Ok(Found::Made(Made::Done)));

    let outcome = w.agree(1, &comment(&pr.id)).await;

    assert_eq!(outcome, made(&format!("Commented on {}.", pr.id)));
    assert_eq!(w.hands.deeds().len(), 1);
    let looks = w.hands.looks.lock().expect("lock").clone();
    let after: Vec<u64> = looks.iter().map(|at| (*at - start).as_secs()).collect();
    assert_eq!(after, [2, 5, 15]);
    assert_eq!(w.last_line().result, "ok");
}

#[tokio::test(start_paused = true)]
async fn only_the_last_look_proves_that_nothing_happened() {
    let w = World::new().await;
    w.hands.answer(Err(lost()));
    for _ in 0..3 {
        w.hands.find(Ok(Found::NotMade(None)));
    }

    let text = text(w.agree(1, &comment(&w.pr().id)).await);

    assert_eq!(text, "Nothing was changed. GitHub didn't get this.");
    assert_eq!((w.hands.look_count(), w.hands.deeds().len()), (3, 1));
    // The next one is a normal try.
    assert!(
        !w.ask(2, &comment(&w.pr().id))
            .await
            .contains("Nobody knows")
    );
}

#[tokio::test(start_paused = true)]
async fn an_unclear_result_asks_the_user() {
    let w = World::new().await;
    let deed = comment(&w.pr().id);
    w.hands.answer(Err(lost()));

    let outcome = w.agree(1, &deed).await;

    let NeedsConfirmation(question) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(
        question.starts_with("Nobody knows whether this worked"),
        "{question}"
    );
    assert!(
        question.contains("Look at it on GitHub first."),
        "{question}"
    );
    assert_eq!(w.hands.deeds().len(), 1);
    assert!(
        w.last_line()
            .result
            .contains("it's unclear whether this worked")
    );
    // Another window is asked the same, whatever it has agreed to before.
    assert_eq!(w.ask(2, &deed).await, question);

    let again = w.say(1, &deed, &YES).await;

    assert!(matches!(again, ActionOutcome::Made { .. }), "{again:?}");
    assert_eq!(w.hands.deeds().len(), 2);
    assert!(!w.ask(3, &deed).await.contains("Nobody knows"));
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_never_comes_is_a_lost_one() {
    let w = World::new().await;
    w.hands.take_seconds(10_000);
    w.hands.find(Ok(Found::Made(Made::Done)));
    let start = Instant::now();

    let outcome = w.agree(1, &comment(&w.pr().id)).await;

    assert!(matches!(outcome, ActionOutcome::Made { .. }), "{outcome:?}");
    assert_eq!(start.elapsed(), Duration::from_secs(52));
    assert_eq!(w.hands.deeds().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_plain_no_is_certain() {
    let w = World::new().await;
    let errors = [
        PortError::Offline,
        PortError::NotSent("GitHub knows you as Sam now, so nothing was sent.".into()),
        PortError::Refused("At least 1 approving review is required.".into()),
    ];
    for (error, number) in errors.into_iter().zip(1..) {
        w.hands.answer(Err(error.clone()));
        let text = text(w.agree(number, &comment(&w.pr().id)).await);
        assert_eq!(text, format!("Nothing was changed. {error}"));
        assert_eq!(w.last_line().result, text);
    }
    assert_eq!(w.hands.look_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_login_that_github_refuses_closes_github() {
    let w = World::new().await;
    let text_of_login = "GitHub doesn't accept your login any more.";
    w.hands.answer(Err(PortError::Login {
        problem: LoginProblem::Rejected,
        text: text_of_login.into(),
    }));
    let deed = comment(&w.pr().id);

    let first = text(w.agree(1, &deed).await);
    let second = text(w.say(2, &deed, &Consent::None).await);

    assert_eq!(first, format!("Nothing was changed. {text_of_login}"));
    assert_eq!(second, first);
    assert_eq!(w.hands.deeds().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn what_github_only_took_is_not_called_done() {
    let w = World::new().await;
    w.hands.answer(Ok(Made::Pending(None)));
    let first = w.agree(1, &merge(&w.pr())).await;
    let taken = "GitHub took this, but it isn't done yet. Look at it again in a moment.";
    let line = w.last_line();
    let ActionOutcome::Taken { text: said, since } = first else {
        panic!("{first:?}");
    };
    assert_eq!(said, taken);
    assert_eq!(w.t.now().doubts[0].since, since);
    assert_eq!(line.result, taken);

    let w = World::new().await;
    w.hands.answer(Ok(Made::Pending(None)));
    w.hands.find(Ok(Found::Made(Made::Pending(None))));
    w.hands
        .find(Ok(Found::NotMade(Some("A check failed.".into()))));
    let second = text(w.agree(1, &merge(&w.pr())).await);
    assert_eq!(second, "Nothing was changed. A check failed.");

    let w = World::new().await;
    w.hands.answer(Ok(Made::Queued));
    let third = w.agree(1, &merge(&w.pr())).await;
    assert!(
        matches!(third, ActionOutcome::Made { text, .. } if text.ends_with("when its turn comes."))
    );
    assert_eq!(w.hands.deeds().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn github_is_read_again_after_a_deed() {
    let w = World::new().await;
    let pr = w.pr();
    let opened = PrId {
        number: 900,
        ..pr.id.clone()
    };
    w.hands.answer(Ok(Made::Opened(opened.clone())));
    let deed = Deed::Open {
        repo: pr.id.repo.clone(),
        branch: "feat/card".into(),
        base: "main".into(),
        title: "Add card form".into(),
        body: String::new(),
        draft: true,
    };

    let expected = ActionOutcome::Made {
        text: format!("Opened {opened}."),
        item: Some(MadeItem::Pr(opened.clone())),
        is_whole: true,
    };
    assert_eq!(w.agree(1, &deed).await, expected);
    wait_ms(1).await;
    assert_eq!(w.t.fake.github_asked().changed, [opened]);

    w.agree(2, &comment(&pr.id)).await;
    wait_ms(1).await;
    assert!(w.t.fake.github_asked().changed.contains(&pr.id));
    w.t.engine.sync().await;
    assert!(!w.t.fake.github_asked().changed.contains(&pr.id));
}

/// Some can stay with GitHub for a day, and they must not hide the others.
#[tokio::test(start_paused = true)]
async fn whatever_github_has_taken_gets_its_turn_to_be_looked_for() {
    let w = World::new().await;
    let names: Vec<String> = (0..7).map(|number| format!("m{number}")).collect();
    for (name, request) in names.iter().zip(1..) {
        w.hands.answer(Ok(Made::Pending(Some(name.clone()))));
        w.agree(request, &known::saying(&w.pr().id, name)).await;
    }
    wait_ms(100).await;
    w.hands.told.lock().expect("lock").clear();

    for _ in 0..2 {
        w.t.engine.sync().await;
        wait_ms(100).await;
    }

    let told = w.hands.told.lock().expect("lock").clone();
    let mut asked: Vec<String> = told.into_iter().filter_map(|sent| sent.id).collect();
    assert_eq!(asked.len(), 10, "a few with each fetch");
    asked.sort();
    asked.dedup();
    assert_eq!(asked, names);
}

/// Nobody can take it back, so it must not read like a plain success.
#[tokio::test(start_paused = true)]
async fn who_wrote_over_somebody_else_hears_of_it() {
    let w = World::new().await;
    let deed = Deed::Describe {
        pr: w.pr().id,
        part: "Written by an agent.".into(),
        was: PartHash(None),
    };
    w.hands.answer(Ok(Made::DoneOver));

    let outcome = w.agree(1, &deed).await;

    let text = format!(
        "Changed the description of {}. Somebody else changed it around the same time, and that \
         can be gone. \"edited\" above the text on GitHub shows every version.",
        w.pr().id
    );
    let expected = ActionOutcome::Made {
        text: text.clone(),
        item: None,
        is_whole: false,
    };
    assert_eq!(outcome, expected);
    assert_eq!(w.last_line().result, text);
}
