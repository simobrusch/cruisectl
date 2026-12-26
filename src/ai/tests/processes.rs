//! Nothing may stay behind, however a run ends.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustix::fs::{AtFlags, CWD, Timespec, Timestamps, utimensat};
use tokio::task::JoinSet;

use super::fake::{PATIENCE, wait_until};
use super::*;

const HOME: &str = "CRUISECTL_TEST_AI_HOME";

/// Tries all at once, since each mostly waits. Each also starts programs and
/// searches for them in the end, so more than a few disturb each other.
async fn side_by_side<T, F>(cases: impl IntoIterator<Item = T>, one: impl Fn(T) -> F)
where
    F: Future<Output = ()> + Send + 'static,
{
    let all: JoinSet<()> = cases.into_iter().map(one).collect();
    all.join_all().await;
}

/// Cancels once the program runs.
async fn cancel_running(fake: &Fake) -> AiError {
    let cancel = CancellationToken::new();
    let stopping = async {
        fake.wait_for("pids").await;
        cancel.cancel();
    };
    let (host, choice, job) = (fake.host(), fake.choice(), job());
    let (result, ()) = tokio::join!(run(&host, &choice, &job, &cancel), stopping);
    result.expect_err("cancelled")
}

#[tokio::test]
async fn cancel_leaves_no_process() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        fake.set("behavior", "stubborn");

        let error = cancel_running(&fake).await;

        assert_eq!(error, AiError::Cancelled);
        assert_eq!(fake.running(), 0, "{kind:?}");
        assert_eq!(fake.folders(), 0);
    }
}

#[tokio::test]
async fn a_program_may_end_by_itself_but_its_children_are_stopped() {
    for kind in Kind::ALL {
        let mut fake = Fake::new(kind);
        fake.set("behavior", "polite");
        // It doesn't need this long.
        fake.limits.interrupt = PATIENCE;
        let start = Instant::now();

        let error = cancel_running(&fake).await;

        assert_eq!(error, AiError::Cancelled);
        assert!(fake.has("interrupted"), "{kind:?}");
        assert_eq!(fake.running(), 0, "{kind:?}");
        assert!(start.elapsed() < PATIENCE);
    }
}

#[tokio::test]
async fn a_slow_program_is_stopped() {
    side_by_side(Kind::ALL, |kind| async move {
        let program = kind.program();
        let mut fake = Fake::new(kind);
        fake.set("behavior", "stubborn");
        // Long enough to start on a busy machine.
        fake.limits.answer = Duration::from_secs(6);

        let error = ask(&fake).await.expect_err("too slow");

        assert_eq!(error, AiError::TooSlow(program));
        assert_eq!(fake.running(), 0, "{kind:?}");
        assert_eq!(fake.folders(), 0);
    })
    .await;
}

#[tokio::test]
async fn endless_output_is_cut() {
    for kind in Kind::ALL {
        let program = kind.program();
        let fake = Fake::new(kind);
        fake.set("behavior", "endless");

        let error = ask(&fake).await.expect_err("too much");

        assert_eq!(error, AiError::TooLarge(program));
        assert_eq!(fake.running(), 0, "{kind:?}");
        assert_eq!(fake.folders(), 0);
    }
}

#[tokio::test]
async fn a_child_that_stays_neither_delays_the_answer_nor_survives_it() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        fake.set("behavior", "untidy");
        let start = Instant::now();

        let reply = ask(&fake).await.expect("should answer");

        assert_eq!(reply.answer, Answer::Checked(answer()));
        assert_eq!(fake.running(), 0, "{kind:?}");
        // Otherwise it would wait for the end of the output.
        assert!(start.elapsed() < Duration::from_secs(4));
    }
}

#[tokio::test]
async fn a_program_that_does_not_read_can_still_answer() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        fake.set("behavior", "deaf");
        let cancel = CancellationToken::new();
        let mut job = job();
        // More than fits into a pipe.
        job.data = json!("a".repeat(1_000_000));

        let result = run(&fake.host(), &fake.choice(), &job, &cancel).await;

        assert_eq!(
            result.expect("should answer").answer,
            Answer::Checked(answer())
        );
    }
}

#[tokio::test]
async fn a_program_that_reads_nothing_and_writes_too_much_is_stopped() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        fake.set("behavior", "flood");
        let mut job = job();
        job.data = json!("a".repeat(1_000_000));

        let (host, choice, cancel) = (fake.host(), fake.choice(), CancellationToken::new());

        let result = run(&host, &choice, &job, &cancel).await;

        let error = result.expect_err("too much");
        assert_eq!(error, AiError::TooLarge(kind.program()));
        assert_eq!(fake.running(), 0, "{kind:?}");
    }
}

#[tokio::test]
async fn a_program_that_answers_but_does_not_end_is_stopped() {
    for behavior in ["lingering", "half-closed"] {
        side_by_side(Kind::ALL, |kind| async move {
            let fake = Fake::new(kind);
            fake.set("behavior", behavior);

            let reply = ask(&fake).await;

            let reply = reply.unwrap_or_else(|error| panic!("{behavior}: {error:?}"));
            assert_eq!(reply.answer, Answer::Checked(answer()), "{kind:?}");
            assert_eq!(fake.running(), 0, "{kind:?}");
        })
        .await;
    }
}

#[tokio::test]
async fn a_child_that_leaves_the_group_is_stopped() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        fake.set("behavior", "runaway");
        ask(&fake).await.expect("should answer");
        assert_eq!(fake.running(), 0, "{kind:?}: after the answer");

        let fake = Fake::new(kind);
        fake.set("behavior", "runaway");
        fake.set("stay", "");
        assert_eq!(cancel_running(&fake).await, AiError::Cancelled);
        assert_eq!(fake.running(), 0, "{kind:?}: after a cancel");
    }
}

#[tokio::test]
async fn a_program_has_no_terminal() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);

        ask(&fake).await.expect("should answer");

        let session = fake.get("session-1");
        let numbers: Vec<_> = session.split_whitespace().collect();
        assert_eq!(numbers[0], numbers[1], "{kind:?}: a session of its own");
        assert_eq!(numbers[2], "0", "{kind:?}: no terminal");
    }
}

#[tokio::test]
async fn only_old_folders_of_our_own_are_cleaned_up() {
    let fake = Fake::new(Kind::Claude);
    let runs = fake.path("runs");
    fs::create_dir(fake.path("elsewhere")).expect("create");
    for name in ["run-old/inside", "run-new", "other"] {
        fs::create_dir_all(runs.join(name)).expect("create");
    }
    fake.set("runs/run-file", "");
    symlink(fake.path("elsewhere"), runs.join("run-link")).expect("link");
    symlink(fake.path("elsewhere"), runs.join("run-old/link")).expect("link");
    fake.set("elsewhere/kept", "");
    for name in ["run-old", "other", "run-file", "run-link"] {
        make_old(&runs.join(name));
    }
    make_old(&fake.path("elsewhere"));

    ask(&fake).await.expect("should answer");

    assert!(!runs.join("run-old").exists());
    for name in ["run-new", "other", "run-file", "run-link"] {
        assert!(fs::symlink_metadata(runs.join(name)).is_ok(), "{name}");
    }
    assert!(fake.has("elsewhere/kept"));
}

/// Two days old. A link itself is changed, not where it leads.
fn make_old(path: &Path) {
    let then = SystemTime::now() - Duration::from_secs(2 * 24 * 60 * 60);
    let then = then.duration_since(UNIX_EPOCH).expect("after 1970");
    let time = Timespec {
        tv_sec: i64::try_from(then.as_secs()).expect("fits"),
        tv_nsec: 0,
    };
    let times = Timestamps {
        last_access: time,
        last_modification: time,
    };
    utimensat(CWD, path, &times, AtFlags::SYMLINK_NOFOLLOW).expect("should set the time");
}

#[tokio::test]
async fn a_run_that_is_dropped_leaves_nothing() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        fake.set("behavior", "stubborn");
        tokio::select! {
            _ = ask(&fake) => panic!("should not end"),
            () = fake.wait_for("pids") => {}
        }

        wait_until(|| fake.running() == 0 && fake.folders() == 0).await;
    }
}

#[tokio::test]
async fn nothing_starts_after_a_cancel() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        let cancel = CancellationToken::new();
        cancel.cancel();

        let result = run(&fake.host(), &fake.choice(), &job(), &cancel).await;

        assert_eq!(result.expect_err("cancelled"), AiError::Cancelled);
        assert!(!fake.has("args-1") && !fake.has("questions"));
    }
}

/// Plays an engine that is killed in the middle of a run.
#[tokio::test]
#[ignore = "started by the next test, in a process of its own"]
async fn engine_that_gets_killed() {
    let variable = |name| std::env::var(name).expect("set by the next test");
    let name = variable("CRUISECTL_TEST_AI_PROGRAM");
    let mut kinds = Kind::ALL.into_iter();
    let kind = kinds.find(|kind| format!("{kind:?}") == name);
    let fake = Fake::at(variable(HOME).into(), None, kind.expect("a program"));
    let _ = ask(&fake).await;
}

/// Starts an engine that asks this program, and kills it once that has begun.
async fn kill_an_engine(fake: &Fake, before: impl AsyncFnOnce()) {
    let test = "ai::tests::processes::engine_that_gets_killed";
    let mut engine = Command::new(std::env::current_exe().expect("this program"))
        .args(["--exact", test, "--ignored"])
        .env(HOME, fake.path(""))
        .env("CRUISECTL_TEST_AI_PROGRAM", format!("{:?}", fake.kind))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("should start");
    fake.wait_for("pids").await;
    before().await;
    engine.kill().expect("should kill");
    engine.wait().expect("should end");
}

#[tokio::test]
async fn nothing_survives_a_killed_engine() {
    for kind in Kind::ALL {
        let fake = Fake::new(kind);
        fake.set("behavior", "stubborn");

        kill_an_engine(&fake, async || assert_eq!(fake.running(), 2, "{kind:?}")).await;

        wait_until(|| fake.running() == 0 && fake.folders() == 0).await;
    }
}

#[tokio::test]
async fn a_child_that_left_the_group_does_not_survive_a_killed_engine() {
    let fake = Fake::new(Kind::Claude);
    fake.set("behavior", "runaway");
    fake.set("stay", "");
    let mut others = Vec::new();

    kill_an_engine(&fake, async || {
        assert_eq!(fake.running(), 1);
        let folder = fake.get("folder-1");
        let run = folder.trim_end().strip_suffix("/work").expect("a folder");
        // Not ours, although they have our words in their variables.
        let line = format!("a\nCRUISECTL_AI_RUN={run}\nb");
        for (name, value) in [
            ("CRUISECTL_AI_RUN", format!("{run}0")),
            ("OTHER", line),
            ("NOT_CRUISECTL_AI_RUN", run.to_string()),
        ] {
            let mut other = tokio::process::Command::new("sleep");
            other.arg("1000").env(name, value).kill_on_drop(true);
            others.push(other.spawn().expect("should start"));
        }
    })
    .await;

    wait_until(|| fake.running() == 0 && fake.folders() == 0).await;
    let survived = others
        .iter_mut()
        .map(|one| matches!(one.try_wait(), Ok(None)));
    assert_eq!(survived.collect::<Vec<_>>(), [true, true, true]);
}

#[tokio::test]
async fn a_wrong_number_does_not_end_the_group_of_others() {
    let fake = Fake::new(Kind::Claude);
    fake.set("behavior", "stubborn");
    let mut other = tokio::process::Command::new("sleep");
    let other = other.arg("1000").process_group(0).kill_on_drop(true);
    let mut other = other.spawn().expect("should start");
    let id = other.id().expect("an id");

    kill_an_engine(&fake, async || {
        let folder = fake.get("folder-1");
        let run = folder.trim_end().strip_suffix("/work").expect("a folder");
        std::fs::write(format!("{run}/pid"), format!("{id}\n")).expect("write");
    })
    .await;

    wait_until(|| fake.running() == 0 && fake.folders() == 0).await;
    assert!(matches!(other.try_wait(), Ok(None)));
}
