//! Which pipeline runs need you.

use super::index::Index;
use super::{WorkItem, work_item};
use crate::domain::{ItemRef, Run, RunState};

/// How the default branch is mostly called, as long as nobody knows its name.
const USUAL_NAMES: [&str; 2] = ["main", "master"];

pub(super) fn run_reasons(s: &Index) -> impl Iterator<Item = WorkItem> {
    s.runs
        .iter()
        .filter(|run| !s.run_index.is_superseded(run))
        .filter_map(|run| run_reason(s, run))
}

fn run_reason(s: &Index, run: &Run) -> Option<WorkItem> {
    let reason = match run.state {
        RunState::WaitingForApproval => "deployment waits".to_string(),
        state if state.has_failed() && is_on_default_branch(s, run) && !agent_works_on(s, run) => {
            format!("{} failed on {}", run.workflow, run.branch)
        }
        _ => return None,
    };
    Some(work_item(ItemRef::Run(run.id), reason, run.at))
}

fn is_on_default_branch(s: &Index, run: &Run) -> bool {
    let repo = s.repos.iter().find(|repo| repo.id == run.repo);
    match repo.and_then(|repo| repo.default_branch.as_ref()) {
        Some(branch) => run.branch == *branch,
        None => USUAL_NAMES.contains(&run.branch.as_str()),
    }
}

/// Whether the run belongs to a pull request whose story an agent is working on.
fn agent_works_on(s: &Index, run: &Run) -> bool {
    s.prs
        .iter()
        .filter(|pr| pr.story.as_ref().is_some_and(|key| s.has_agent(key)))
        .any(|pr| s.run_index.runs_of(pr).any(|other| other.id == run.id))
}
