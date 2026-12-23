//! Changes that wait while Jira gives no answer at all. One after the other,
//! they would keep the user waiting for minutes.

use jiff::{SignedDuration, Timestamp};

use super::fake::{Reply, after, failing, panicking};
use super::*;
use crate::jira::refused;
use crate::ports::LoginProblem;

fn broken_off() -> PortError {
    PortError::NoAnswer("The connection broke off.".into())
}

/// Five changes into the same sprint. The last one also needs a second change
/// of its story.
async fn five_into_one_sprint(t: &Setup) -> Vec<JoinHandle<ActionOutcome>> {
    let mut tasks = Vec::new();
    for name in ["PAY-142", "PAY-151", "PAY-155", "PAY-157", "PAY-158"] {
        tasks.push(t.start(set_sprint(&[name], Some(43))).await);
    }
    tasks.push(t.start(move_to("PAY-158", "Done")).await);
    tasks
}

#[tokio::test(start_paused = true)]
async fn if_jira_hangs_all_that_waits_for_the_same_place_is_named_and_logged() {
    let t = synced_engine().await;
    t.fake.on_fetch(after(60));
    t.fake.on_change(after(60));
    let tasks = five_into_one_sprint(&t).await;
    let elsewhere = t.start(set_sprint(&["PAY-148"], None)).await;

    wait_ms(41_000).await;

    let mut outcomes = Vec::new();
    for task in tasks {
        assert!(task.is_finished());
        outcomes.push(task.await.expect("act"));
    }
    let text = "The changes of PAY-151, PAY-155, PAY-157, PAY-158 weren't sent, \
        because Jira didn't answer.";
    assert_eq!(outcomes[1], failed(text));
    assert!(outcomes[2..].iter().all(|outcome| *outcome == done("")));
    // The line of PAY-148 is where it began, before all these ended.
    let log: Vec<(String, String)> = t.now().log[..5]
        .iter()
        .map(|entry| (entry.what.clone(), entry.result.clone()))
        .collect();
    let entry = |what: &str, name: &str| {
        let result = format!("The change of {name} wasn't sent, because Jira didn't answer.");
        (what.to_string(), result)
    };
    let expected = [
        entry("move to Done", "PAY-158"),
        entry("move to Sprint 43", "PAY-158"),
        entry("move to Sprint 43", "PAY-157"),
        entry("move to Sprint 43", "PAY-155"),
        entry("move to Sprint 43", "PAY-151"),
    ];
    assert_eq!(log, expected);
    assert_eq!(t.fake.changes().len(), 2, "PAY-148 goes to another place");
    assert!(t.pending().is_empty());
    let text = "PAY-148: Jira didn't answer, so it's unclear whether this worked. Sync to check.";
    assert_eq!(elsewhere.await.expect("act"), failed(text));
}

/// Each client hears of its own changes.
#[tokio::test(start_paused = true)]
async fn if_jira_hangs_every_client_hears_of_its_changes() {
    let t = synced_engine().await;
    t.fake.on_fetch(after(60));
    t.fake.on_change(after(60));
    t.start(set_sprint(&["PAY-142"], Some(43))).await;
    let mine = t.start(set_sprint(&["PAY-151"], Some(43))).await;
    let engine = t.engine.clone();
    let act = async move {
        let action = set_sprint(&["PAY-155"], Some(43));
        engine.act(Uuid::new_v4(), 0, action, true).await
    };
    let theirs = tokio::spawn(act);

    for (task, name) in [(mine, "PAY-151"), (theirs, "PAY-155")] {
        let text = format!("The change of {name} wasn't sent, because Jira didn't answer.");
        assert_eq!(task.await.expect("act"), failed(&text));
    }
}

/// The time limit, a panic and an adapter that says so mean the same. After
/// these ends of the check, the next call would fail as well.
#[tokio::test(start_paused = true)]
async fn without_an_answer_to_change_and_check_nothing_more_is_sent() {
    let busy = PortError::Busy {
        until: Timestamp::UNIX_EPOCH,
    };
    let login = refused(LoginProblem::Rejected);
    let cases = [
        (after(60), failing(broken_off())),
        (failing(broken_off()), after(60)),
        (failing(broken_off()), panicking()),
        (panicking(), failing(broken_off())),
        (failing(broken_off()), failing(PortError::Offline)),
        (failing(broken_off()), failing(busy)),
        (failing(broken_off()), failing(login)),
    ];
    for (number, (change, check)) in cases.into_iter().enumerate() {
        let t = synced_engine().await;
        // Slow enough that the others wait.
        t.fake.on_change(Reply {
            wait: Duration::from_secs(1),
            ..change
        });
        t.fake.on_fetch(check);

        let tasks = five_into_one_sprint(&t).await;
        for task in tasks {
            task.await.expect("act");
        }

        assert_eq!(t.fake.changes().len(), 1, "case {number}");
        assert!(t.pending().is_empty());
    }
}

/// Jira made the change, but nobody could see that. Behind the story that was
/// the last one, the next one would not be at the end.
#[tokio::test(start_paused = true)]
async fn without_a_check_that_worked_nothing_goes_to_the_same_place() {
    let odd = || PortError::Other("Odd.".into());
    let until = Timestamp::now() + SignedDuration::from_secs(60);
    let silent = "The change of PAY-157 wasn't sent, because Jira didn't answer.";
    let other = "PAY-157: the next change wasn't sent, because the one before it wasn't confirmed.";
    for (change, text) in [(broken_off(), silent), (odd(), other)] {
        for check in [
            failing(PortError::Busy { until }),
            failing(refused(LoginProblem::Rejected)),
            failing(PortError::Offline),
            failing(broken_off()),
            failing(odd()),
            failing(PortError::Refused("No.".into())),
            after(60),
            panicking(),
        ] {
            let t = synced_engine().await;
            t.fake.on_change(Reply {
                wait: Duration::from_secs(1),
                takes: 1,
                ..failing(change.clone())
            });
            let case = format!("{change:?}, then {:?} after {:?}", check.error, check.delay);
            t.fake.on_fetch(check);
            let first = t.start(rank("PAY-155", None)).await;
            t.fake.on_change(Reply::default());
            let next = t.start(rank("PAY-157", None)).await;
            // It goes to another list.
            let elsewhere = t.start(rank("PAY-161", Some("PAY-160"))).await;

            first.await.expect("act");

            assert_eq!(next.await.expect("act"), failed(text), "{case}");
            assert_eq!(t.fake.changes().len(), 2, "{case}");
            let text = "Moved PAY-161 before PAY-160.";
            assert_eq!(elsewhere.await.expect("act"), done(text), "{case}");
        }
    }
}

/// The check shows what became of the first change.
#[tokio::test(start_paused = true)]
async fn after_a_check_that_worked_the_waiting_changes_go_out() {
    let no_sense = failing(PortError::Other("This makes no sense.".into()));
    let cases = [
        (after(60), Reply::default()),
        (failing(broken_off()), Reply::default()),
        (no_sense, Reply::default()),
    ];
    for (number, (change, check)) in cases.into_iter().enumerate() {
        let t = synced_engine().await;
        t.fake.on_change(Reply {
            wait: Duration::from_secs(1),
            ..change
        });
        t.fake.on_fetch(check);
        let first = t.start(set_sprint(&["PAY-142"], Some(43))).await;
        t.fake.on_change(Reply::default());
        let second = t.start(set_sprint(&["PAY-151"], Some(43))).await;

        first.await.expect("act");

        let second = second.await.expect("act");
        let moved = done("Moved PAY-151 to Sprint 43.");
        assert_eq!(second, moved, "case {number}");
    }
}

/// For one story, the change may have worked.
#[tokio::test(start_paused = true)]
async fn a_lost_answer_that_the_adapter_reports_is_checked() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        takes: 1,
        ..failing(broken_off())
    });

    let outcome = t.act(move_to("PAY-142", "Done")).await;

    assert_eq!(outcome, done("Moved PAY-142 to Done."));
}

/// The port names the reason, and the engine what it means.
#[tokio::test(start_paused = true)]
async fn the_user_reads_once_that_it_is_unclear() {
    let t = synced_engine().await;
    t.fake.on_change(failing(broken_off()));

    let outcome = t.act(move_to("PAY-142", "Done")).await;

    let text = "PAY-142: The connection broke off. It's unclear whether this worked. \
        The board shows what Jira says now.";
    assert_eq!(outcome, failed(text));
}
