//! Makes a snapshot small enough for one message.
//!
//! One that is too long would lock the client out for good: the data is saved,
//! so the next engine would have the same trouble.

use tokio::io::AsyncWrite;

use crate::domain::work::WorkView;
use crate::domain::{Gap, Pr, Run, Session, Snapshot};
use crate::protocol::{FrameError, ToUi, write_frame};

const LEFT_OUT: &str = "Some details are too large to show.";
const NO_GITHUB: &str = "The pull requests and pipelines are too large to show.";
const TOO_MUCH: &str = "There is too much data to show.";

/// What goes if a snapshot is too long, until it fits.
const STEPS: [fn(Snapshot) -> Snapshot; 5] = [
    without_outputs,
    without_texts,
    without_checks,
    without_github,
    bare,
];

/// Sends the snapshot, as much of it as fits.
pub(super) async fn write_snapshot(
    writer: &mut (impl AsyncWrite + Unpin),
    snapshot: Snapshot,
) -> Result<(), FrameError> {
    let mut message = ToUi::Snapshot(Box::new(snapshot));
    for step in STEPS {
        let written = write_frame(writer, &message).await;
        message = match (written, message) {
            // Nothing was written, so the connection is still fine.
            (Err(FrameError::TooLong(_)), ToUi::Snapshot(snapshot)) => {
                ToUi::Snapshot(Box::new(step(*snapshot)))
            }
            (written, _) => return written,
        };
    }
    write_frame(writer, &message).await
}

/// Without what the agents said.
fn without_outputs(snapshot: Snapshot) -> Snapshot {
    let has_words = snapshot
        .works
        .iter()
        .flatten()
        .any(|x| x.last_run.is_some());
    if !has_words && snapshot.sessions.iter().all(|x| x.output.is_empty()) {
        return snapshot;
    }
    let works = snapshot.works.map(|works| {
        let works = works.into_iter().map(|work| WorkView {
            last_run: None,
            ..work
        });
        works.collect()
    });
    let sessions = snapshot.sessions.into_iter().map(|session| Session {
        output: String::new(),
        ..session
    });
    let sessions = sessions.collect();
    with_problem(
        Snapshot {
            sessions,
            works,
            ..snapshot
        },
        LEFT_OUT,
    )
}

/// Without what the user wrote for GitHub. It stays on disk.
fn without_texts(snapshot: Snapshot) -> Snapshot {
    if snapshot.texts.is_empty() && snapshot.reviews.is_empty() {
        return snapshot;
    }
    let (texts, reviews) = (Vec::new(), Vec::new());
    with_problem(
        Snapshot {
            texts,
            reviews,
            ..snapshot
        },
        LEFT_OUT,
    )
}

/// Without the checks and jobs. Nothing may look ready because of that.
fn without_checks(snapshot: Snapshot) -> Snapshot {
    let has_checks = snapshot.prs.iter().any(|pr| !pr.checks.is_empty());
    let has_jobs = snapshot.runs.iter().any(|run| !run.known_jobs().is_empty());
    if !has_checks && !has_jobs {
        return snapshot;
    }
    let prs = snapshot.prs.into_iter().map(|pr| {
        if pr.checks.is_empty() {
            return pr;
        }
        Pr {
            checks: Vec::new(),
            clean: pr.clean.with_gap(Gap::MoreThanWeRead("checks".into())),
            ..pr
        }
    });
    let runs = snapshot
        .runs
        .into_iter()
        .map(|run| Run { jobs: None, ..run });
    let (prs, runs) = (prs.collect(), runs.collect());
    with_problem(
        Snapshot {
            prs,
            runs,
            ..snapshot
        },
        LEFT_OUT,
    )
}

/// Without the pull requests and pipelines, so that the stories are still there.
fn without_github(snapshot: Snapshot) -> Snapshot {
    if snapshot.prs.is_empty() && snapshot.runs.is_empty() {
        return snapshot;
    }
    let (prs, runs) = (Vec::new(), Vec::new());
    with_problem(
        Snapshot {
            prs,
            runs,
            ..snapshot
        },
        NO_GITHUB,
    )
}

fn with_problem(snapshot: Snapshot, problem: &str) -> Snapshot {
    let old = snapshot.problems.into_iter().filter(|old| old != problem);
    Snapshot {
        problems: old.chain([problem.into()]).collect(),
        is_cut: true,
        ..snapshot
    }
}

/// Only what never grows. The user can still quit and stop the engine.
fn bare(snapshot: Snapshot) -> Snapshot {
    Snapshot {
        sprints: Vec::new(),
        columns: Vec::new(),
        stories: Vec::new(),
        repos: Vec::new(),
        prs: Vec::new(),
        runs: Vec::new(),
        sessions: Vec::new(),
        works: None,
        edits: Vec::new(),
        posts: Vec::new(),
        pending: Vec::new(),
        under_way: Vec::new(),
        doubts: Vec::new(),
        texts: Vec::new(),
        cancelled: Vec::new(),
        ended: Vec::new(),
        log: Vec::new(),
        problems: vec![TOO_MUCH.to_string()],
        is_cut: true,
        ..snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::KeptText;
    use crate::domain::fixtures::snapshot;
    use crate::domain::samples::{kept_text, prs};
    use crate::protocol::read_frame;

    /// Each one fits, but nobody can stop the user from writing more of them.
    #[tokio::test]
    async fn many_long_texts_do_not_keep_the_rest_away() {
        let long = KeptText {
            notes: Vec::new(),
            me: Some("a".repeat(6 << 20)),
            ..kept_text()
        };
        let whole = Snapshot {
            texts: vec![long; 3],
            prs: prs(),
            problems: Vec::new(),
            ..snapshot()
        };
        let mut sent = Vec::new();

        let written = write_snapshot(&mut sent, whole.clone()).await;

        assert!(written.is_ok(), "{written:?}");
        let message = read_frame(&mut sent.as_slice()).await;
        let Ok(Some(ToUi::Snapshot(shown))) = message else {
            panic!("no snapshot");
        };
        assert_eq!(shown.texts, []);
        assert_eq!(shown.prs, whole.prs);
        assert_eq!(shown.problems, [LEFT_OUT]);
        assert!(shown.is_cut);
    }
}
