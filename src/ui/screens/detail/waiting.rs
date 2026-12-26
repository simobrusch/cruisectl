//! Who has to do what next.

use jiff::Timestamp;

use super::shorten::name as short;
use super::subject::Subject;
use super::words::{count, open_threads};
use super::work::agent;
use crate::domain::work::{Hold, Phase, WorkView};
use crate::domain::{
    Flaw, MergeBlock, MergeState, Person, Pr, Readiness, RunState, Session, SessionState, Verdict,
    Wants, is_mergeable,
};
use crate::ui::text::clean;

const YOU: &str = "You";

#[derive(Debug)]
pub struct Wait {
    pub who: String,
    pub what: String,
    pub since: Option<Timestamp>,
    /// Whether somebody was asked for this and can be too late.
    pub is_asked: bool,
}

impl Wait {
    fn new(who: impl Into<String>, what: impl Into<String>, since: Option<Timestamp>) -> Self {
        Self {
            who: who.into(),
            what: what.into(),
            since,
            is_asked: false,
        }
    }

    fn asked(self) -> Self {
        Self {
            is_asked: true,
            ..self
        }
    }

    pub fn is_mine(&self) -> bool {
        self.who == YOU
    }
}

/// What everybody has to do, starting with you.
pub fn waits(subject: &Subject) -> Vec<Wait> {
    if subject.is_done() {
        return Vec::new();
    }
    let works = subject.works.iter();
    let mut waits: Vec<Wait> = works.filter_map(|work| wait_for_work(work)).collect();
    waits.extend(subject.newest_session().map(wait_for_agent));
    for pr in subject.prs.iter().filter(|pr| pr.is_open()) {
        waits.extend(wait_for_author(subject, pr));
        waits.extend(waits_for_reviewers(subject, pr));
        waits.extend(waits_for_runs(subject, pr));
    }
    if waits.is_empty() {
        waits.extend(next_step(subject));
    }
    waits.sort_by_key(|wait| !wait.is_mine());
    waits
}

/// Of a pull request that the team has, the rest of the page says who has to do what.
fn wait_for_work(work: &WorkView) -> Option<Wait> {
    let agent = short(&agent(work));
    let (who, what) = match (work.phase, &work.hold) {
        (Phase::Merged | Phase::Dropped, _) => return None,
        (_, Some(Hold::Paused)) => (YOU.into(), format!("Let {agent} go on")),
        (_, Some(Hold::TakenOver)) => (YOU.into(), "Build it, you have taken over".into()),
        (_, Some(_)) => (YOU.into(), format!("Answer {agent}")),
        _ if work.trouble.is_some() => (YOU.into(), format!("Help {agent}, it is stuck")),
        (Phase::Clean, None) => (YOU.into(), "Send it to the team".into()),
        (Phase::WithTeam, None) => return None,
        (Phase::Queued, None) => (agent, "Waits to begin".into()),
        (Phase::Checking, None) => (agent, "Waits for GitHub".into()),
        (Phase::Doing(_), None) if work.wait.is_some() => (agent, "Waits".into()),
        (Phase::Doing(step), None) => (agent, step.to_string()),
    };
    Some(Wait::new(who, what, Some(work.since)))
}

fn wait_for_agent(session: &Session) -> Wait {
    let agent = short(&session.agent);
    let (who, what) = match &session.state {
        SessionState::Working => (agent.clone(), "Works on it".into()),
        // It may wait for something, but doesn't tell.
        SessionState::Running { .. } => (agent.clone(), "Runs".into()),
        SessionState::Waiting(why) => (YOU.into(), wish(why.wants, &agent)),
        SessionState::Failed(_) => (YOU.into(), format!("Help {agent}, it failed")),
        SessionState::Stalled => (YOU.into(), format!("Help {agent}, it stalled")),
        SessionState::Finished => (YOU.into(), format!("Check what {agent} did")),
        SessionState::Ended(_) => (YOU.into(), format!("Check on {agent}, it ended")),
    };
    Wait::new(who, what, Some(session.since))
}

fn wish(wants: Wants, agent: &str) -> String {
    match wants {
        Wants::Unknown | Wants::Answer => format!("Answer {agent}"),
        Wants::Permission => format!("Give {agent} permission"),
        Wants::Login => format!("Log in {agent}"),
        Wants::Turn => format!("Go on with {agent}"),
    }
}

/// The number comes before any name, so that it stays if a row is cut.
///
/// While an agent works on the pull request, only comments and nothing else is
/// left to its author.
fn wait_for_author(subject: &Subject, pr: &Pr) -> Vec<Wait> {
    let author = name(subject, &pr.author);
    let number = pr.id.number;
    let wait = |what: String, since| Wait::new(author.clone(), what, Some(since));
    let mut waits = Vec::new();
    let remarks = pr.remarks.iter().flatten();
    let open: Vec<_> = remarks
        .filter(|c| !c.from_ai && c.open && c.author.id != pr.author.id)
        .collect();
    if let Some(oldest) = open.iter().map(|comment| comment.at).min() {
        let comments = count(open.len(), "comment", "comments");
        waits.push(wait(format!("Answer {comments} on #{number}"), oldest).asked());
    }
    if let Some(open) = pr.unread_threads() {
        let what = format!("Look at {} on #{number}", open_threads(open));
        waits.push(wait(what, pr.updated).asked());
    }
    if subject.is_agent_working() {
        return waits;
    }
    let states = subject.run_index.check_states(pr).into_iter();
    let failed = states.filter(|(state, _)| state.has_failed());
    // One that has no time comes before all others.
    if let Some(newest) = failed.map(|(_, at)| at).max() {
        let what = format!("Fix the checks of #{number}");
        waits.push(Wait::new(author.clone(), what, newest));
    }
    let is_cut_off = |run: &Progress| matches!(run.state, RunState::Cancelled | RunState::Stale);
    for run in all_runs(subject, pr).into_iter().filter(is_cut_off) {
        let what = if run.is_of_service {
            format!("Look at {} on GitHub", run.workflow)
        } else {
            format!("Run again for #{number}: {}", run.workflow)
        };
        waits.push(Wait::new(author.clone(), what, run.at));
    }
    for review in &pr.reviewers {
        if review.verdict == Verdict::ChangesRequested {
            let reviewer = name(subject, &review.person);
            let want = if reviewer == YOU { "want" } else { "wants" };
            let what = format!("Change #{number} as {reviewer} {want}");
            waits.push(wait(what, pr.updated));
        }
    }
    waits.extend(hurdles(pr).into_iter().map(|what| wait(what, pr.updated)));
    if waits.is_empty() && is_mergeable(pr) {
        waits.push(wait(format!("Merge #{number}"), pr.updated));
    }
    // It may be nothing to fix, so it doesn't hide the merge.
    let flaws = pr.clean.flaws().iter();
    let of_ai = flaws.filter(|flaw| matches!(flaw, Flaw::OpenAiRemark(_)));
    let of_ai = of_ai.count();
    if of_ai > 0 {
        let comments = count(of_ai, "comment", "comments");
        waits.push(wait(
            format!("Look at {comments} of an AI on #{number}"),
            pr.updated,
        ));
    }
    waits
}

/// What else the author has to do before the merge, as far as nobody was asked to.
fn hurdles(pr: &Pr) -> Vec<String> {
    let number = pr.id.number;
    let by = match &pr.merge {
        MergeState::Blocked { by, .. } => &by[..],
        MergeState::Ready | MergeState::Unknown(_) => &[],
    };
    let is_blocked = |block| by.contains(&block);
    let lacks_approval = is_blocked(MergeBlock::ReviewMissing)
        || is_blocked(MergeBlock::CodeOwnerMissing)
        || is_blocked(MergeBlock::LastPushNotApproved);
    // Whoever has to answer already is waited for, and nobody reviews a draft.
    let is_open_to_review = !pr.draft
        && !pr
            .reviewers
            .iter()
            .any(|review| matches!(review.verdict, Verdict::Waiting | Verdict::ChangesRequested));
    let hurdles = [
        (
            pr.has_conflict(),
            format!("Resolve the conflicts of #{number}"),
        ),
        (
            is_blocked(MergeBlock::Behind),
            format!("Bring #{number} up to date"),
        ),
        (
            lacks_approval && is_open_to_review,
            format!("Ask for a review of #{number}"),
        ),
    ];
    let hurdles = hurdles.into_iter().filter(|(is_there, _)| *is_there);
    hurdles.map(|(_, what)| what).collect()
}

fn waits_for_reviewers(subject: &Subject, pr: &Pr) -> Vec<Wait> {
    let waiting = pr
        .reviewers
        .iter()
        .filter(|r| r.verdict == Verdict::Waiting);
    let wait = |review: &crate::domain::Review| {
        let what = format!("Review #{}", pr.id.number);
        let who = if review.is_team {
            short(&review.name())
        } else {
            name(subject, &review.person)
        };
        Wait::new(who, what, review.asked).asked()
    };
    waiting.map(wait).collect()
}

fn waits_for_runs(subject: &Subject, pr: &Pr) -> Vec<Wait> {
    let wait = |run: Progress| {
        let workflow = run.workflow;
        let (who, what) = match run.state {
            RunState::Running => (workflow, format!("Runs for #{}", pr.id.number)),
            RunState::Queued => (workflow, format!("Waits to start for #{}", pr.id.number)),
            RunState::WaitingForApproval => (YOU.into(), format!("Approve {workflow}")),
            RunState::ActionRequired | RunState::Other => {
                (YOU.into(), format!("Look at {workflow} on GitHub"))
            }
            _ => return None,
        };
        Some(Wait::new(who, what, run.at))
    };
    let runs = all_runs(subject, pr).into_iter();
    runs.filter_map(wait).collect()
}

/// A run, as far as it matters who has to do something about it.
struct Progress {
    workflow: String,
    /// Another service than GitHub Actions, where nobody can start it again from here.
    is_of_service: bool,
    state: RunState,
    at: Option<Timestamp>,
}

/// The runs that count, and those that only their checks tell about.
fn all_runs(subject: &Subject, pr: &Pr) -> Vec<Progress> {
    let (known, _) = subject.runs_of(pr);
    let known = known.into_iter().map(|run| Progress {
        workflow: short(&run.workflow),
        is_of_service: false,
        state: run.state,
        at: Some(run.at),
    });
    let mut unknown: Vec<(Option<u64>, Progress)> = Vec::new();
    for check in subject.run_index.other_checks(pr) {
        let state = check.state.into();
        let same = unknown
            .iter_mut()
            .find(|(id, _)| id.is_some() && *id == check.run);
        if let Some((_, run)) = same {
            run.at = run.at.into_iter().chain(check.at).min();
            if weight(state) < weight(run.state) {
                run.state = state;
            }
            continue;
        }
        let run = Progress {
            workflow: short(check.workflow.as_ref().unwrap_or(&check.name)),
            is_of_service: check.run.is_none(),
            state,
            at: check.at,
        };
        unknown.push((check.run, run));
    }
    known
        .chain(unknown.into_iter().map(|(_, run)| run))
        .collect()
}

/// The lightest job says how its run stands: what somebody has to do comes first,
/// then what goes on, and how it ended last.
fn weight(state: RunState) -> u8 {
    match state {
        RunState::WaitingForApproval => 0,
        RunState::ActionRequired | RunState::Other => 1,
        RunState::Running => 2,
        RunState::Queued => 3,
        RunState::Failed | RunState::TimedOut | RunState::StartupFailure => 4,
        RunState::Cancelled | RunState::Stale => 5,
        RunState::Passed | RunState::Neutral | RunState::Skipped => 6,
    }
}

/// The next step where nothing is going on.
fn next_step(subject: &Subject) -> Option<Wait> {
    let Some(story) = subject.story else {
        let pr = subject.prs.iter().find(|pr| pr.is_open())?;
        let what = format!("Go on with #{}", pr.id.number);
        return Some(Wait::new(name(subject, &pr.author), what, None));
    };
    let mut prs = subject.prs.iter();
    let all_merged = prs.clone().any(|pr| pr.is_merged()) && !prs.any(|pr| pr.is_open());
    let done = subject.snapshot.done_column();
    let done = done.and_then(|at| subject.snapshot.columns.get(at));
    let what = match (&story.readiness, done) {
        (_, Some(done)) if all_merged => format!("Move the story to {}", clean(&done.name)),
        (Readiness::Unclear(_), _) if subject.is_unstarted() => "Clarify the story".into(),
        (Readiness::TooBig(_), _) if subject.is_unstarted() => "Split the story".into(),
        _ if story.assignee.is_none() => "Take the story".into(),
        _ if subject.is_unstarted() => "Start the story".into(),
        _ => "Go on with the story".into(),
    };
    let who = story.assignee.as_ref();
    let who = who.map_or("Anyone".into(), |person| name(subject, person));
    Some(Wait::new(who, what, None))
}

fn name(subject: &Subject, person: &Person) -> String {
    if subject.is_me(person) {
        YOU.into()
    } else {
        short(&person.name)
    }
}
