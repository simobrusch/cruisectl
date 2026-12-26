//! What GitHub says about the pull request of a work. Whatever nobody could read is a gap,
//! so that a work never goes on as if it was fine.

use std::collections::BTreeMap;

use jiff::SignedDuration;

use super::deeds::no_look;
use super::findings::{Findings, Standing};
use super::words::Words;
use crate::domain::work::{
    Facts, FirstError, Found, Phase, PrState, StepEnd, Work, Yield, failed_checks, refusing_title,
};
use crate::domain::{Check, CheckState, Content, Evidence, Gap, Pr, Sha, Subject};
use crate::domain::{Failure as WhyFailed, PrState as State};
use crate::ports::GitHub;
use crate::store::{NoteKind, SavedWork, StepPart, StepResult};

/// Of so many failed runs, the first errors are read. More are hardly ever red at once, and
/// each takes several requests.
const MOST_RUNS: usize = 5;

impl Words {
    pub(super) async fn read_facts(&self, github: &dyn GitHub, saved: &SavedWork) -> Facts {
        let work = &saved.work;
        let standing = match (
            self.book.notes(NoteKind::Finding, work.id).await,
            &work.pushed,
        ) {
            (Ok(notes), Some(head)) => Findings::of(&notes, work).standing(head),
            // As long as nobody can look, nobody has reviewed it.
            _ => Standing::default(),
        };
        let read = match &work.pr {
            Some(id) => github.pr_with_evidence(id).await.ok().flatten(),
            None => None,
        };
        let is_read = read.is_some();
        let (title, pr, evidence) = match read {
            Some((pr, evidence)) => (pr.title.clone(), state_of(&pr), evidence),
            None => (String::new(), known_state(work), nothing_read(work)),
        };
        let mut facts = Facts {
            evidence,
            findings: standing.findings,
            disputes: standing.disputes,
            unjudged: standing.unjudged,
            wants_review: standing.wants_review,
            weakened: Vec::new(),
            errors: Vec::new(),
            title,
            can_retitle: false,
            since_push: self.since_push(work).await,
            pr,
        };
        if is_read && needs_errors(work, &facts.evidence) {
            self.add_errors(github, work, &mut facts).await;
            self.add_title(saved, &mut facts).await;
        }
        facts
    }

    /// How long GitHub has had this commit. If nobody knows, its checks may still start.
    async fn since_push(&self, work: &Work) -> SignedDuration {
        let steps = self.book.steps(work.id).await.map(|steps| steps.items);
        let ends = steps.iter().flatten().filter_map(|line| match &line.part {
            StepPart::Ended { result, at, .. } => match result {
                StepResult::Said(StepEnd::Done(Yield::Pushed(commit)))
                | StepResult::Seen(Yield::Pushed(commit))
                    if Some(commit) == work.pushed.as_ref() =>
                {
                    Some(*at)
                }
                _ => None,
            },
            StepPart::Began(_) => None,
        });
        let passed = ends.max().map(|at| self.clock.now().duration_since(at));
        passed.unwrap_or_default().max(SignedDuration::ZERO)
    }

    /// The first errors of the failed checks. They say whether a round has changed anything,
    /// and whether a check is about the title.
    async fn add_errors(&self, github: &dyn GitHub, work: &Work, facts: &mut Facts) {
        let mut runs: BTreeMap<(u64, u32), Vec<Check>> = BTreeMap::new();
        for check in failed_checks(&facts.evidence) {
            if let (Some(run), Some(attempt)) = (check.run, check.attempt) {
                runs.entry((run, attempt)).or_default().push(check);
            }
        }
        for ((run, attempt), checks) in runs.into_iter().take(MOST_RUNS) {
            let at = Subject::Failure {
                repo: work.repo.clone(),
                run,
                attempt,
            };
            match github.look(&at).await {
                Ok(Content::Failure(why)) => {
                    let errors = checks.iter().filter_map(|check| first_error(&why, check));
                    facts.errors.extend(errors);
                }
                // It can be there in a moment, and a check that nobody knows would start a
                // round for nothing.
                Err(error) if no_look(&error) == Found::Unclear => {
                    let what = format!("why {} failed", checks[0].name);
                    facts.evidence.gaps.push(Gap::SourceFailed(what));
                }
                // GitHub deletes old logs, and not everybody may read them.
                Ok(_) | Err(_) => {}
            }
        }
    }

    async fn add_title(&self, saved: &SavedWork, facts: &mut Facts) {
        if saved.work.counts.is_retitled || refusing_title(facts).is_empty() {
            return;
        }
        match self.retitled(saved).await {
            Ok(Some(new)) => facts.can_retitle = new.was == facts.title,
            Ok(None) => {}
            Err(failure) if failure.again => {
                let what = "what a new title needs".into();
                facts.evidence.gaps.push(Gap::SourceFailed(what));
            }
            Err(_) => {}
        }
    }
}

/// Only for a work that is about to do something about its checks: it takes some requests.
fn needs_errors(work: &Work, evidence: &Evidence) -> bool {
    let is_running =
        |check: &Check| matches!(check.state, CheckState::Waiting | CheckState::Running);
    work.phase == Phase::Checking
        && work.hold.is_none()
        && work.pushed.as_ref() == Some(&evidence.head)
        && !evidence.checks.iter().any(is_running)
}

fn first_error(why: &WhyFailed, check: &Check) -> Option<FirstError> {
    let mut jobs = why.jobs.iter();
    let job = match check.job {
        Some(id) => jobs.find(|job| job.id == id),
        // The check is the whole run, and the cause comes first.
        None => jobs.next(),
    };
    let text = job?.finding.as_ref()?.text.join("\n");
    Some(FirstError {
        check: check.name.clone(),
        text,
    })
}

fn state_of(pr: &Pr) -> PrState {
    match pr.state {
        State::Merged(_) => PrState::Merged,
        State::Closed(_) => PrState::Closed,
        State::Open if pr.draft => PrState::Draft,
        State::Open => PrState::Ready,
    }
}

/// As it was at the last look. Otherwise a work that the team has would look as if somebody
/// had taken it back, only because GitHub is away.
fn known_state(work: &Work) -> PrState {
    if work.is_ready {
        PrState::Ready
    } else {
        PrState::Draft
    }
}

fn nothing_read(work: &Work) -> Evidence {
    Evidence {
        head: work.pushed.clone().unwrap_or_else(|| Sha(String::new())),
        checks: Vec::new(),
        runs: None,
        required: Vec::new(),
        ai_remarks: Vec::new(),
        conflict: None,
        changed_checks: Vec::new(),
        gaps: vec![Gap::SourceFailed("the pull request".into())],
    }
}
