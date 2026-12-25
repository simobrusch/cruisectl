//! Starts a workflow, runs it again or cancels it.

use jiff::{SignedDuration, Timestamp};

use super::Opened;
use crate::domain::{Deed, PrId, Run, Snapshot};

mod again;
pub(super) mod list;
mod new;
pub(super) mod page;
mod values;

/// GitHub starts no older run again.
const LONGEST: SignedDuration = SignedDuration::from_hours(30 * 24);
/// The attempt after as many starts as GitHub allows for one run.
const LAST_ATTEMPT: u32 = 51;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wish {
    /// A run of its own, on the branch of this pull request if there is one.
    New(Option<PrId>),
    /// The run with this ID once more.
    Again(u64),
    Cancel(u64),
}

/// For `:run` and for a run under the cursor.
pub fn open(wish: &Wish, s: &Snapshot) -> Result<Opened, String> {
    match wish {
        Wish::New(pr) => new::open(pr.as_ref(), s),
        Wish::Again(id) => {
            let run = find(*id, s)?;
            can_run_again(run, s)?;
            Ok(Opened::Form(Box::new(again::AgainForm::new(run))))
        }
        Wish::Cancel(id) => cancel(find(*id, s)?, s, Timestamp::now()),
    }
}

fn find(id: u64, s: &Snapshot) -> Result<&Run, String> {
    let run = s.runs.iter().find(|run| run.id == id);
    run.ok_or_else(|| "This run isn't in the list any more.".into())
}

/// What is known here. GitHub is asked once more right before the run starts.
fn can_run_again(run: &Run, s: &Snapshot) -> Result<(), String> {
    let repo = s.repos.iter().find(|repo| repo.id == run.repo);
    // When GitHub told us about the run, which was started then or earlier.
    let seen = repo.and_then(|repo| repo.synced_at);
    let is_old = seen.is_some_and(|seen| seen.duration_since(run.at) > LONGEST);
    let why = if run.state.may_go_on() {
        "This run isn't over yet. Wait for its end, or cancel it first."
    } else if run.attempt >= LAST_ATTEMPT {
        "GitHub starts a run again at most 50 times. Start a new one with :run."
    } else if is_old {
        "GitHub starts a run again only for 30 days. Start a new one with :run."
    } else {
        return Ok(());
    };
    Err(why.into())
}

/// The first time it's an ordinary cancel, which lets the jobs clean up. Force is only
/// offered once GitHub had a minute for that.
fn cancel(run: &Run, s: &Snapshot, now: Timestamp) -> Result<Opened, String> {
    if !run.state.may_go_on() {
        return Err("This run is over already.".into());
    }
    let force = s.may_force(&run.repo, run.id, run.attempt, now);
    let mut cancelled = s.cancelled.iter();
    let was_cancelled = cancelled.any(|cancelled| {
        (&cancelled.repo, cancelled.run, cancelled.attempt) == (&run.repo, run.id, run.attempt)
    });
    if was_cancelled && !force {
        let why = "GitHub is ending this run. If it still runs in a minute, you can force it.";
        return Err(why.into());
    }
    let cancel = Deed::Cancel {
        repo: run.repo.clone(),
        run: run.id,
        attempt: run.attempt,
        force,
    };
    Ok(Opened::Deed(Box::new(cancel.into())))
}
