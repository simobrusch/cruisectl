//! Makes a snapshot small enough for one message.
//!
//! One that is too long would lock the client out for good: the data is saved,
//! so the next engine would have the same trouble.

use tokio::io::AsyncWrite;

use crate::domain::Snapshot;
use crate::protocol::{FrameError, ToUi, write_frame};

const LEFT_OUT: &str = "Some details are too large to show.";
const TOO_MUCH: &str = "There is too much data to show.";

/// Sends the snapshot. If it is too long, long details are left out, the
/// biggest kind first, until it fits.
pub(super) async fn write_snapshot(
    writer: &mut (impl AsyncWrite + Unpin),
    snapshot: Snapshot,
) -> Result<(), FrameError> {
    let mut message = ToUi::Snapshot(Box::new(snapshot));
    loop {
        let written = write_frame(writer, &message).await;
        message = match (written, message) {
            // Nothing was written, so the connection is still fine.
            (Err(FrameError::TooLong(_)), ToUi::Snapshot(snapshot)) if !is_bare(&snapshot) => {
                ToUi::Snapshot(Box::new(smaller(*snapshot)))
            }
            (written, _) => return written,
        };
    }
}

/// Long texts that the user can do without.
#[derive(Clone, Copy)]
enum Detail {
    Patches,
    Logs,
    Outputs,
}

/// Without the biggest kind of detail, or without anything once all are gone.
fn smaller(snapshot: Snapshot) -> Snapshot {
    let kinds = [Detail::Patches, Detail::Logs, Detail::Outputs];
    let sizes = kinds.map(|kind| (size(&snapshot, kind), kind));
    match sizes.into_iter().max_by_key(|(size, _)| *size) {
        Some((1.., kind)) => without(snapshot, kind),
        _ => bare(snapshot),
    }
}

fn size(snapshot: &Snapshot, kind: Detail) -> usize {
    match kind {
        Detail::Patches => {
            let files = snapshot.prs.iter().flat_map(|pr| &pr.files);
            files.map(|file| file.patch.len()).sum()
        }
        Detail::Logs => snapshot.runs.iter().map(|r| r.log_excerpt.len()).sum(),
        Detail::Outputs => snapshot.sessions.iter().map(|s| s.output.len()).sum(),
    }
}

fn without(mut snapshot: Snapshot, kind: Detail) -> Snapshot {
    match kind {
        Detail::Patches => {
            let files = snapshot.prs.iter_mut().flat_map(|pr| &mut pr.files);
            files.for_each(|file| file.patch.clear());
        }
        Detail::Logs => snapshot
            .runs
            .iter_mut()
            .for_each(|run| run.log_excerpt.clear()),
        Detail::Outputs => snapshot
            .sessions
            .iter_mut()
            .for_each(|session| session.output.clear()),
    }
    if !snapshot.problems.iter().any(|line| line == LEFT_OUT) {
        snapshot.problems.push(LEFT_OUT.to_string());
    }
    snapshot
}

/// Only what never grows. The user can still quit and stop the engine.
fn bare(snapshot: Snapshot) -> Snapshot {
    Snapshot {
        sprints: Vec::new(),
        columns: Vec::new(),
        stories: Vec::new(),
        prs: Vec::new(),
        runs: Vec::new(),
        sessions: Vec::new(),
        pending: Vec::new(),
        log: Vec::new(),
        problems: vec![TOO_MUCH.to_string()],
        ..snapshot
    }
}

fn is_bare(snapshot: &Snapshot) -> bool {
    snapshot.problems == [TOO_MUCH]
}
