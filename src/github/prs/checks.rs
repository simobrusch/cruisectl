//! The checks of a commit, as GitHub describes them.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::Deserialize;

use super::{Oid, Part};
use crate::domain::{Check, CheckState, Gap, Need};

/// What a list tells about the checks of the newest commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::github) struct Checks {
    pub all: Vec<Check>,
    /// How GitHub sums up all of them, also those that a cut list leaves out. `None`
    /// if there are none, or if they are unknown.
    pub summary: Option<String>,
    /// What it doesn't tell.
    pub gaps: Vec<Gap>,
}

impl Checks {
    /// Whether these have nothing that `whole` lacks, and the other way round as far
    /// as a cut list can tell.
    pub fn agree_with(&self, whole: &Self) -> bool {
        let is_cut = |gap: &Gap| matches!(gap, Gap::MoreThanWeRead(_));
        let has_all = self.gaps.iter().any(is_cut) || self.all.len() == whole.all.len();
        let is_same = has_all && self.summary == whole.summary;
        is_same && self.all.iter().all(|check| whole.all.contains(check))
    }
}

/// Whether another look at them can bring something new.
pub(in crate::github) fn may_go_on(checks: &[Check]) -> bool {
    use CheckState::{ActionRequired, AwaitingApproval, Running, Waiting};
    let goes_on = [ActionRequired, AwaitingApproval, Running, Waiting];
    checks.iter().any(|check| goes_on.contains(&check.state))
}

#[derive(Debug, Deserialize)]
pub(in crate::github) struct Commits {
    nodes: Vec<Option<OfPr>>,
}

#[derive(Debug, Deserialize)]
struct OfPr {
    commit: Commit,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    #[serde(flatten)]
    id: Oid,
    status_check_rollup: Option<Rollup>,
}

#[derive(Debug, Deserialize)]
struct Rollup {
    state: String,
    contexts: Part<Context>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "__typename")]
pub(in crate::github) enum Context {
    #[serde(rename_all = "camelCase")]
    CheckRun {
        database_id: Option<u64>,
        name: String,
        status: String,
        conclusion: Option<String>,
        started_at: Option<Timestamp>,
        completed_at: Option<Timestamp>,
        details_url: Option<String>,
        check_suite: Option<Box<Suite>>,
    },
    #[serde(rename_all = "camelCase")]
    StatusContext {
        context: String,
        state: String,
        target_url: Option<String>,
        created_at: Option<Timestamp>,
    },
}

/// The checks of one app for one commit. Those of a workflow run have the run.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::github) struct Suite {
    status: Option<String>,
    conclusion: Option<String>,
    app: Option<Id>,
    workflow_run: Option<WorkflowRun>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Id {
    database_id: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkflowRun {
    database_id: Option<u64>,
    run_attempt: Option<u32>,
    created_at: Option<Timestamp>,
    event: Option<String>,
    workflow: Option<Workflow>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Workflow {
    database_id: Option<u64>,
    name: Option<String>,
}

/// `lacks_checks` says whether GitHub refused to give them.
pub(super) fn of_list(commits: Option<Commits>, head: &str, lacks_checks: bool) -> Checks {
    let nothing = |gap| Checks {
        gaps: vec![gap],
        ..Checks::default()
    };
    if lacks_checks {
        return nothing(Gap::ChecksNotReadable);
    }
    let commits = commits.into_iter().flat_map(|commits| commits.nodes);
    let newest = commits.flatten().next().map(|of_pr| of_pr.commit);
    let Some(newest) = newest.filter(|commit| commit.id.oid == head) else {
        return nothing(Gap::SourceFailed("the checks".into()));
    };
    // Without a check, there is no summary of them either.
    let Some(rollup) = newest.status_check_rollup else {
        return nothing(Gap::NoCheckRan);
    };
    let is_whole = rollup.contexts.is_whole();
    let contexts = rollup.contexts.nodes.into_iter().flatten().collect();
    of_contexts(contexts, Some(rollup.state), is_whole)
}

pub(in crate::github) fn of_contexts(
    contexts: Vec<Context>,
    summary: Option<String>,
    is_whole: bool,
) -> Checks {
    let gap = match contexts.is_empty() {
        _ if !is_whole => Some(Gap::MoreThanWeRead("checks".into())),
        true => Some(Gap::NoCheckRan),
        false => None,
    };
    let mut jobs: Vec<Job> = contexts.into_iter().map(job).collect();
    tell_attempts_apart(&mut jobs);
    Checks {
        all: jobs.into_iter().map(|job| job.check).collect(),
        summary,
        gaps: gap.into_iter().collect(),
    }
}

/// The run itself, with the name of its workflow. `None` if it isn't one: many apps
/// open a suite for each commit and never say anything in it.
pub(in crate::github) fn of_suite(suite: Suite) -> Option<Check> {
    let run = suite.workflow_run?;
    let status = suite.status.unwrap_or_default();
    let state = match state_of_run(&status, suite.conclusion.as_deref()) {
        // Before a run of a stranger has any job, somebody has to allow it.
        CheckState::ActionRequired => CheckState::AwaitingApproval,
        state => state,
    };
    // Of a later attempt, this is still the time of the first one.
    let is_first = run.run_attempt == Some(1);
    let (workflow_id, workflow) = run
        .workflow
        .map_or((None, None), |file| (file.database_id, file.name));
    Some(Check {
        name: workflow.clone().unwrap_or_default(),
        workflow,
        workflow_id,
        event: run.event,
        app: suite.app.and_then(|app| app.database_id),
        run: run.database_id,
        attempt: run.run_attempt,
        state,
        at: run.created_at.filter(|_| is_first),
        ..nameless()
    })
}

struct Job {
    /// With the newest attempt of its run.
    check: Check,
    ended: Option<Timestamp>,
}

fn nameless() -> Check {
    Check {
        name: String::new(),
        workflow: None,
        workflow_id: None,
        event: None,
        pr: None,
        app: None,
        run: None,
        attempt: None,
        state: CheckState::Other,
        need: Need::Unknown,
        job: None,
        url: None,
        at: None,
    }
}

fn job(context: Context) -> Job {
    match context {
        Context::CheckRun {
            database_id,
            name,
            status,
            conclusion,
            started_at,
            completed_at,
            details_url,
            check_suite,
        } => {
            let (app, run) = check_suite.map_or((None, None), |x| (x.app, x.workflow_run));
            let (run, attempt, event, workflow) = run.map_or((None, None, None, None), |run| {
                (run.database_id, run.run_attempt, run.event, run.workflow)
            });
            let (workflow_id, workflow) =
                workflow.map_or((None, None), |file| (file.database_id, file.name));
            let check = Check {
                name,
                workflow,
                workflow_id,
                event,
                app: app.and_then(|app| app.database_id),
                run,
                attempt,
                state: state_of_run(&status, conclusion.as_deref()),
                // Only a check of a workflow is one of its jobs.
                job: database_id.filter(|_| run.is_some()),
                url: details_url,
                at: started_at,
                ..nameless()
            };
            let ended = completed_at;
            Job { check, ended }
        }
        Context::StatusContext {
            context,
            state,
            target_url,
            created_at,
        } => {
            let check = Check {
                name: context,
                state: match state.as_str() {
                    "EXPECTED" => CheckState::Waiting,
                    "PENDING" => CheckState::Running,
                    "SUCCESS" => CheckState::Passed,
                    "FAILURE" | "ERROR" => CheckState::Failed,
                    _ => CheckState::Other,
                },
                url: target_url,
                at: created_at,
                ..nameless()
            };
            Job { check, ended: None }
        }
    }
}

/// GitHub names the newest attempt of a run and not that of its jobs. If a job began
/// after all others of its name had ended, those are from before. In doubt they all
/// count, since a matrix can have several of one name.
fn tell_attempts_apart(jobs: &mut [Job]) {
    let mut same: BTreeMap<_, Vec<usize>> = BTreeMap::new();
    for (index, Job { check, .. }) in jobs.iter().enumerate() {
        if check.attempt.is_some_and(|attempt| attempt > 1) {
            let key = (check.run, check.app, check.name.clone());
            same.entry(key).or_default().push(index);
        }
    }
    for mut indices in same.into_values() {
        if indices.iter().any(|index| jobs[*index].check.at.is_none()) {
            continue;
        }
        indices.sort_by_key(|index| jobs[*index].check.at);
        let mut round = 0;
        let mut rounds = Vec::new();
        // `None` while one of them still runs.
        let mut ended = Some(Timestamp::MIN);
        for index in &indices {
            let job = &jobs[*index];
            let is_later = ended.zip(job.check.at).is_some_and(|(end, at)| at >= end);
            if is_later && !rounds.is_empty() {
                round += 1;
            }
            rounds.push(round);
            ended = ended.zip(job.ended).map(|(end, new)| end.max(new));
        }
        for (index, of_job) in indices.into_iter().zip(rounds) {
            let check = &mut jobs[index].check;
            let newest = check.attempt.unwrap_or(1);
            check.attempt = Some(newest.saturating_sub(round - of_job).max(1));
        }
    }
}

fn state_of_run(status: &str, conclusion: Option<&str>) -> CheckState {
    match (status, conclusion) {
        ("QUEUED" | "PENDING" | "REQUESTED", _) => CheckState::Waiting,
        ("WAITING", _) => CheckState::AwaitingApproval,
        ("IN_PROGRESS", _) => CheckState::Running,
        ("COMPLETED", Some(conclusion)) => match conclusion {
            "SUCCESS" => CheckState::Passed,
            "FAILURE" => CheckState::Failed,
            "NEUTRAL" => CheckState::Neutral,
            "SKIPPED" => CheckState::Skipped,
            "CANCELLED" => CheckState::Cancelled,
            "TIMED_OUT" => CheckState::TimedOut,
            "ACTION_REQUIRED" => CheckState::ActionRequired,
            "STARTUP_FAILURE" => CheckState::StartupFailure,
            "STALE" => CheckState::Stale,
            _ => CheckState::Other,
        },
        _ => CheckState::Other,
    }
}
