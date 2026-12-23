//! Which pipeline runs need you.

use super::index::Index;
use super::{WorkItem, work_item};
use crate::domain::{ItemRef, Run, RunState};

/// The branch whose failed runs need you.
const MAIN_BRANCH: &str = "main";

pub(super) fn run_reasons(s: &Index) -> impl Iterator<Item = WorkItem> {
    s.runs
        .iter()
        .filter(|run| !s.run_index.is_superseded(run))
        .filter_map(|run| run_reason(s, run))
}

fn run_reason(s: &Index, run: &Run) -> Option<WorkItem> {
    let reason = match run.state {
        RunState::WaitingForApproval => "deployment waits".to_string(),
        state if state.has_failed() && run.branch == MAIN_BRANCH && !agent_works_on(s, run) => {
            format!("{} failed on {MAIN_BRANCH}", run.workflow)
        }
        _ => return None,
    };
    Some(work_item(ItemRef::Run(run.id), reason, run.at))
}

/// Whether the run belongs to a pull request whose story an agent is working on.
fn agent_works_on(s: &Index, run: &Run) -> bool {
    s.prs
        .iter()
        .filter(|pr| pr.story.as_ref().is_some_and(|key| s.has_agent(key)))
        .any(|pr| s.run_index.runs_of(pr).any(|other| other.id == run.id))
}
