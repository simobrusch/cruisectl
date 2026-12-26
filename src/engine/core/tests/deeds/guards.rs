//! One test for each check that another one would hide.

use super::*;

/// The first answer is for the question about something else.
#[tokio::test(start_paused = true)]
async fn a_yes_is_only_for_the_deed_that_was_asked_about() {
    let w = World::new().await;
    let pr = w.pr().id;
    let asked = Deed::Comment {
        pr: pr.clone(),
        body: "One.".into(),
    };
    let other = Deed::Comment {
        pr,
        body: "Two.".into(),
    };
    let question = w.ask(1, &asked).await;
    assert_eq!(w.ask(2, &other).await, question, "it reads the same");

    let outcome = w.say(1, &other, &YES).await;

    assert!(matches!(outcome, NeedsConfirmation(_)), "{outcome:?}");
    assert!(w.hands.deeds().is_empty());
}

/// While the user reads it, the pull request becomes unclean.
#[tokio::test(start_paused = true)]
async fn a_yes_is_only_for_the_question_that_was_shown() {
    let w = World::new().await;
    let pr = w.pr();
    let deed = merge(&pr);
    let first = w.ask(1, &deed).await;
    let id = pr.id.clone();
    let flaw = |data: &mut GitHubData| {
        for pr in data.prs.iter_mut().filter(|pr| pr.id == id) {
            pr.clean = crate::domain::Cleanliness::NotClean {
                flaws: vec![crate::domain::Flaw::Conflict],
                gaps: Vec::new(),
            };
        }
    };
    w.tell(flaw).await;
    w.t.engine.sync().await;

    let outcome = w.say(1, &deed, &YES).await;

    let NeedsConfirmation(second) = outcome else {
        panic!("{outcome:?}");
    };
    assert_ne!(first, second);
    assert!(w.hands.deeds().is_empty());
}

/// The log line is there already, but the stop came before the call.
#[tokio::test(start_paused = true)]
async fn what_is_dropped_while_the_disk_writes_is_not_sent() {
    let w = World::new().await;
    let deed = comment(&w.pr().id);
    w.ask(1, &deed).await;
    w.t.engine.lock().store.be_slow(Duration::from_secs(2));
    let (engine, client, me) = (w.t.engine.clone(), w.t.me, w.login());
    let errand = deed.into();
    let doing = async move { engine.do_deed(client, 1, Some(&me), errand, &YES).await };
    let task = tokio::spawn(doing);
    wait_ms(500).await;

    w.t.engine.give_up_waiting();

    let text = text(task.await.expect("no panic"));
    assert_eq!(text, "Nothing was changed. The engine is stopping.");
    wait_ms(10_000).await;
    assert!(w.hands.deeds().is_empty());
}

/// The user takes it out of the settings after the yes, while something else about
/// the run is on its way.
#[tokio::test(start_paused = true)]
async fn an_approval_that_waits_needs_the_name_if_the_settings_change() {
    let w = World::new().await;
    let run = w.run();
    let set = |names: &[&str]| {
        let names = names.iter().map(|name| (*name).to_string());
        *w.t.fake.quick.lock().expect("lock") = names.collect();
    };
    let first = Deed::Cancel {
        repo: run.repo.clone(),
        run: run.id,
        attempt: run.attempt,
        force: false,
    };
    set(&["production"]);
    w.hands.take_seconds(5);
    let cancelling = w.begin(1, &first).await;
    let approving = w.begin(2, &deploy(&run)).await;

    set(&[]);

    cancelling.await.expect("no panic");
    let outcome = approving.await.expect("no panic");
    assert!(
        matches!(outcome, ActionOutcome::NeedsTyped { .. }),
        "{outcome:?}"
    );
    assert_eq!(w.hands.deeds(), [first]);
}

#[tokio::test(start_paused = true)]
async fn a_deployment_of_another_commit_is_refused() {
    let w = World::new().await;
    let run = Run {
        head: Sha("e".repeat(40)),
        ..w.run()
    };

    let text = text(w.say(1, &deploy(&run), &Consent::None).await);

    assert!(text.contains("Look at it again"), "{text}");
}

/// A long question takes GitHub nearly half a minute.
#[tokio::test(start_paused = true)]
async fn a_look_may_take_half_a_minute() {
    let w = World::new().await;
    w.t.fake.look_takes(Duration::from_secs(31));
    let at = crate::domain::Subject::Talk(w.pr().id);

    let answer = w.t.engine.look_at(at).await;

    assert!(answer.is_ok(), "{answer:?}");
}
