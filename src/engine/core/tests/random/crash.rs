//! What the next engine knows after the last one ended without a word.

use uuid::Uuid;

use super::super::*;
use super::{Game, rounds};
use crate::domain::{LogEntry, Stage};
use crate::engine::change::{Change, Progress};

fn may_be_in_jira(change: &Change) -> bool {
    !change.done.is_empty() || !matches!(change.progress, Progress::NotSent)
}

fn log_after_a_start(t: &Setup) -> Vec<LogEntry> {
    let engine = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    engine.subscribe().borrow().log.clone()
}

/// Nothing more gets on the disk. Returns the log there.
async fn crash(t: &Setup) -> Vec<LogEntry> {
    let disk = t.engine.lock().store.clone();
    disk.close();
    disk.until_idle().await;
    open_store(&t.dir).recent_log(100).expect("log").items
}

/// The only line of this action.
fn line_of(id: Option<Uuid>, log: &[LogEntry], when: &str) -> LogEntry {
    let lines: Vec<_> = log.iter().filter(|line| line.id == id).collect();
    assert_eq!(lines.len(), 1, "{when}: {id:?} in {log:?}");
    lines[0].clone()
}

/// Returns how many changes were on their way.
async fn assert_unknown_after_a_crash(t: &Setup, when: &str) -> usize {
    let (shown, sent) = {
        let state = t.engine.lock();
        let sent = state.changes.iter().filter(|change| may_be_in_jira(change));
        let ids: Vec<_> = sent.map(|change| state.log_id(change.id)).collect();
        (state.log.lines().to_vec(), ids)
    };
    let saved = crash(t).await;

    let log = log_after_a_start(t);

    // A result is saved shortly after it is shown. Without it, the line is
    // unknown, but it is never gone if Jira may have the change.
    let is_open = |line: &LogEntry| line.stage == Stage::Sent;
    for line in shown
        .iter()
        .filter(|line| !is_open(line) && line.id.is_some())
    {
        let after = line_of(line.id, &log, when);
        let is_true = after == *line || after.is_unknown();
        assert!(is_true, "{when}: {line:?}, {after:?}");
    }
    for (after, before) in log.iter().zip(&saved) {
        let is_unknown = after.id == before.id && after.is_unknown();
        assert!(
            if is_open(before) {
                is_unknown
            } else {
                after == before
            },
            "{when}: {after:?}"
        );
    }
    assert_eq!(log.len(), saved.len(), "{when}");
    for id in &sent {
        assert!(id.is_some(), "{when}: a sent change is not on the log");
        let after = line_of(*id, &log, when);
        assert!(after.is_unknown(), "{when}: {after:?}");
    }
    // Some of them were not sent yet, and may not even be on the disk.
    for line in shown.iter().filter(|line| is_open(line)) {
        let after = log.iter().filter(|after| after.id == line.id);
        for after in after {
            assert!(after.is_unknown(), "{when}: {after:?}");
        }
    }
    assert_eq!(log_after_a_start(t), log, "{when}: the second start");
    sent.len()
}

/// The engine ends after a random number of ticks, without a word.
async fn play_and_crash(round: u64) -> usize {
    let mut game = Game::new(round).await;
    let ticks = 5 + game.random.below(20);
    for tick in 0..ticks {
        game.tick(&format!("round {round}, tick {tick}")).await;
    }
    assert_unknown_after_a_crash(&game.t, &format!("round {round}, crash")).await
}

#[tokio::test(start_paused = true)]
async fn after_a_crash_every_change_that_jira_may_have_is_unknown() {
    let mut unknown = 0;
    let rounds = rounds();
    for round in 0..rounds {
        unknown += play_and_crash(round).await;
    }
    let rounds = usize::try_from(rounds).expect("not that many rounds");
    assert!(unknown > rounds / 5, "only {unknown} were on their way");
}
