//! What holds whatever an agent does or says.

use std::sync::Arc;
use std::time::Instant;

use super::super::disks::Space;
use super::super::follow::{Cut, Followed};
use super::super::watch::Limit;
use super::*;
use crate::domain::work::LimitKind;
use crate::pty::start_piped;

const LONG: Duration = Duration::from_secs(3600);

/// Something of it is always left, whatever we do.
fn with_leftovers(stage: &mut Stage) {
    stage.runner.start = Arc::new(|launch, input| Ok(start_piped(launch, input)?.pretend_left()));
}

#[tokio::test]
async fn what_can_not_be_ended_fails_the_step() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Stage::playing("");
    with_leftovers(&mut stage);
    let end = stage.run(job()).await;
    let (why, again) = failure(&end);
    assert!(why.contains("could not be ended") && !again, "{why}");

    let stop = CancellationToken::new();
    let place = stage.place();
    let tests = stage.runner.run_test(&place, "echo fine", LONG, stop);
    let why = tests.await.err().expect("it says so");
    assert!(why.contains("could not be ended"), "{why}");
}

/// Otherwise the user would only see that the time was up.
#[test]
fn a_strange_start_counts_more_than_a_limit() {
    let stage = Stage::new();
    let strange = StepEnd::Failed {
        why: "strange".into(),
        again: false,
    };
    let followed = Followed {
        cut: Some(Cut::Limit(Limit::Time)),
        code: None,
        is_left: false,
    };
    let how = |is_strange| {
        let end = strange.clone();
        stage.runner.how(end, &followed, is_strange, &job())
    };
    assert_eq!(how(true), strange);
    assert_eq!(how(false), StepEnd::Limit(LimitKind::Time));
}

#[tokio::test]
async fn a_step_that_we_cut_has_no_answer() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::new();
    let plan = include_str!("../claude/tests/lines/plan.jsonl");
    let mut job = with_limits(LONG, LONG);
    job.rights = Rights::Read;
    job.shape = Some(serde_json::json!({"type": "object"}));
    stage.play_only(&format!("cat >/dev/null; cat <<'LINES'\n{plan}\nLINES"));
    let end = stage.run(job.clone()).await;
    assert!(is_done(&end) && end.answer.is_some(), "{end:?}");

    stage.play_only(&format!(
        "trap 'exit 0' INT; cat >/dev/null; cat <<'LINES'\n{plan}\nLINES
         while :; do sleep 0.05; done"
    ));
    job.limits.time = Duration::from_secs(2);
    let end = stage.run(job).await;
    assert_eq!(end.end, StepEnd::Limit(LimitKind::Time));
    assert!(end.answer.is_none());
}

#[tokio::test]
async fn a_nearly_full_disk_ends_everything_at_once() {
    if !has_sandbox() {
        return;
    }
    let mut stage = Stage::new();
    stage.runner.room = |_| {
        Some(Space {
            free: 1000,
            all: 1_000_000,
            free_files: 1000,
            files: 1000,
        })
    };
    // It would not end if somebody asked.
    let stubborn = "trap '' INT; echo half >made; while :; do sleep 0.05; done";
    stage.play_only(stubborn);
    let begun = Instant::now();
    let end = stage.run(with_limits(LONG, LONG)).await;
    let (why, again) = failure(&end);
    assert!(why.contains("disk") && !again && why.len() <= 100, "{why}");

    let stop = CancellationToken::new();
    let end = stage
        .runner
        .run_test(&stage.place(), stubborn, LONG, stop)
        .await;
    assert_eq!(
        end.map(|end| (end.how, end.code)),
        Ok((TestStop::DiskFull, None))
    );
    assert!(begun.elapsed() < Duration::from_secs(9));
    assert_eq!(stage.running(), 0);
}

/// Only the length of the file is set here, so nothing fills the disk.
#[tokio::test]
async fn a_single_file_has_a_limit() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::new();
    let stop = CancellationToken::new();
    let script = "ulimit -f; truncate -s 1G fine && echo small
         (truncate -s 100G large) || echo refused; (ulimit -f unlimited) || echo stays";
    let place = stage.place();
    let end = stage.runner.run_test(&place, script, LONG, stop);
    let output = end.await.map(|end| end.output).unwrap_or_default();
    for part in ["small", "refused", "stays"] {
        assert!(output.contains(part), "{part}: {output}");
    }
}

#[tokio::test]
async fn it_says_when_nothing_limits_the_memory() {
    if !has_sandbox() {
        return;
    }
    // Without the way to systemd in its environment.
    let stage = Stage::playing("");
    assert!(stage.run(job()).await.is_memory_open);
    let stop = CancellationToken::new();
    let end = stage.runner.run_test(&stage.place(), ":", LONG, stop).await;
    assert_eq!(end.map(|end| end.is_memory_open), Ok(true));
}

/// A command of the agent can write to the output of its program.
#[tokio::test]
async fn forged_events_move_no_limit() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::new();
    let far = 250_000_000_000_u64;
    stage.play_only(&format!(
        "while :; do
             echo '{{\"type\":\"system\",\"subtype\":\"api_retry\",\"usage_limit\":{{\"resets_at\":{far}}}}}'
             echo '{{\"type\":\"rate_limit_event\",\"rate_limit_info\":{{\"status\":\"rejected\",\"resetsAt\":{far}}}}}'
             sleep 0.1
         done"
    ));
    let end = stage.run(with_limits(Duration::from_secs(2), LONG)).await;
    assert_eq!(end.end, StepEnd::Limit(LimitKind::Time));
    // One that misses the first signal has ten more seconds to end.
    assert!((2..60).contains(&end.spent.seconds));
}

const LOST: &str = "No conversation found with session ID: x";

#[tokio::test]
async fn only_a_missing_conversation_is_lost() {
    if !has_sandbox() {
        return;
    }
    let stage = Stage::playing(&format!(
        "mkdir -p \"$CLAUDE_CONFIG_DIR/projects/shop\"
         echo said >\"$CLAUDE_CONFIG_DIR/projects/shop/{CONVERSATION}.jsonl\""
    ));
    assert!(is_done(&stage.run(job()).await));
    // It is there, whoever says something else.
    stage.play_only(&format!("echo '{LOST}' >&2; exit 1"));
    let mut job = job();
    job.conversation.is_started = true;
    assert!(!stage.run(job.clone()).await.is_conversation_lost);

    job.conversation.id = Uuid::from_u128(9);
    assert!(stage.run(job.clone()).await.is_conversation_lost);
    let error = format!(
        r#"{{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["{LOST}"]}}"#
    );
    stage.play_only(&format!("echo '{error}'; exit 1"));
    assert!(stage.run(job.clone()).await.is_conversation_lost);

    // The agent only talks about it, and then its program crashes.
    let words = format!(
        r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"{LOST}"}}]}}}}"#
    );
    let fine =
        format!(r#"{{"type":"result","subtype":"success","is_error":false,"result":"{LOST}"}}"#);
    for script in [
        format!("echo '{fine}'; exit 1"),
        format!("echo '{words}'; exit 1"),
        format!("echo '{words}'; echo '{LOST}' >&2; exit 1"),
        format!("echo '{words}'; echo '{error}'; exit 1"),
        format!(
            "{}; echo '{LOST}' >&2; exit 1",
            "echo '{\"type\":\"system\",\"subtype\":\"init\"}'"
        ),
    ] {
        stage.play_only(&script);
        assert!(
            !stage.run(job.clone()).await.is_conversation_lost,
            "{script}"
        );
    }
}
