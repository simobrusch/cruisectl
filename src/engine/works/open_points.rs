//! What GitHub says about the open points of a pull request, right before an agent is told
//! of them.

use super::deeds::no_job;
use super::outside::{Failure, NoJob};
use super::words::Words;
use crate::domain::work::{MOST_JOBS, Open, Work};
use crate::domain::{
    Check, CheckState, Content, Failure as WhyFailed, Log, PrId, Subject, Talk, newest,
};
use crate::ports::PortError;

const OTHER_COMMIT: &str =
    "GitHub shows another newest commit than the one that was pushed from here";

#[derive(Default)]
pub(super) struct OnGitHub {
    /// Each check that is open for the work, and what it is now. A rerun has given its jobs
    /// new IDs, and with nothing beside it, it hasn't failed any more.
    pub checks: Vec<(Open, Vec<Open>)>,
    pub failures: Vec<(u64, WhyFailed)>,
    pub logs: Vec<(u64, Log)>,
    /// `None` if no comment is open.
    pub talk: Option<Talk>,
}

impl OnGitHub {
    /// The points to tell an agent of, instead of those that are open for the work.
    pub fn now(&self, told: &[Open]) -> Vec<Open> {
        let checks = |point: &Open| self.checks.iter().find(|(old, _)| old == point);
        let now = told.iter().map(|point| match checks(point) {
            Some((_, now)) => now.clone(),
            None => vec![point.clone()],
        });
        now.flatten().collect()
    }

    /// Those of `told` that no agent hears of if it doesn't hear of `missing`.
    pub fn not_told(&self, told: &[Open], missing: &[Open]) -> Vec<Open> {
        let is_missing = |point: &Open| {
            let mut checks = self.checks.iter();
            let all = checks.find(|(old, _)| old == point).map(|(_, now)| now);
            all.map_or(missing.contains(point), |now| {
                now.iter().all(|one| missing.contains(one))
            })
        };
        told.iter()
            .filter(|point| is_missing(point))
            .cloned()
            .collect()
    }
}

impl Words {
    /// Reads what an agent needs to know about these points, and nothing else.
    pub(super) async fn on_github(&self, work: &Work, told: &[Open]) -> Result<OnGitHub, NoJob> {
        let mut found = OnGitHub::default();
        let has_checks = told.iter().any(|point| matches!(point, Open::Check { .. }));
        let has_remarks = told.iter().any(|point| matches!(point, Open::Remark(_)));
        if !has_checks && !has_remarks {
            return Ok(found);
        }
        let pr = work.pr.as_ref().ok_or_else(|| Failure {
            why: "nobody knows which pull request it is about".into(),
            again: false,
        })?;
        if has_checks {
            self.add_checks(&mut found, work, pr, told).await?;
        }
        if has_remarks {
            let talk = self.talk(pr).await.map_err(|error| no_job(&error))?;
            found.talk = Some(talk);
        }
        Ok(found)
    }

    pub(super) async fn talk(&self, pr: &PrId) -> Result<Talk, PortError> {
        match self.github.look(&Subject::Talk(pr.clone())).await? {
            Content::Talk(talk) => Ok(talk),
            _ => Err(something_else()),
        }
    }

    async fn add_checks(
        &self,
        found: &mut OnGitHub,
        work: &Work,
        pr: &PrId,
        told: &[Open],
    ) -> Result<(), NoJob> {
        let shown = self.github.pr(pr).await.map_err(|error| no_job(&error))?;
        let again = |why: &str| Failure {
            why: why.into(),
            again: true,
        };
        let shown = shown.ok_or_else(|| again("GitHub doesn't show the pull request"))?;
        // The checks would be about files that aren't in the folder.
        if work.pushed.as_ref() != Some(&shown.head) {
            return Err(again(OTHER_COMMIT).into());
        }
        let checks = newest(shown.checks);
        let mut asked = Vec::new();
        for point in told {
            let Open::Check { name, run, job } = point else {
                continue;
            };
            let is_whole_run = is_whole_run(&checks, name, *run, *job);
            let now = if is_whole_run {
                vec![point.clone()]
            } else {
                failed_now(&checks, name, *run, *job)
            };
            let runs = now.iter().filter_map(|one| match one {
                Open::Check { run, .. } => *run,
                _ => None,
            });
            for run in runs {
                // Of one that nobody may read, once is enough too.
                if !asked.contains(&run) {
                    asked.push(run);
                    let attempt = newest_attempt(work, &checks, run);
                    self.add_failure(found, work, run, attempt).await?;
                }
            }
            // Only its jobs say how the run is.
            let has_passed = is_whole_run
                && found.failures.iter().any(|(id, why)| {
                    let is_told = why.is_workflow_broken || why.missing.is_some();
                    Some(*id) == *run && why.jobs.is_empty() && !is_told
                });
            let now = if has_passed { Vec::new() } else { now };
            found.checks.push((point.clone(), now));
        }
        self.add_logs(found, work).await
    }

    async fn add_failure(
        &self,
        found: &mut OnGitHub,
        work: &Work,
        run: u64,
        attempt: u32,
    ) -> Result<(), NoJob> {
        let subject = Subject::Failure {
            repo: work.repo.clone(),
            run,
            attempt,
        };
        match self.github.look(&subject).await {
            Ok(Content::Failure(why)) => found.failures.push((run, why)),
            // The agent hears that nobody could read it.
            Ok(_) | Err(PortError::Refused(_)) => {}
            Err(error) => return Err(no_job(&error)),
        }
        Ok(())
    }

    /// The whole logs of the jobs that an order has room for.
    async fn add_logs(&self, found: &mut OnGitHub, work: &Work) -> Result<(), NoJob> {
        for (run, job, step) in with_log(found) {
            let subject = Subject::Log {
                repo: work.repo.clone(),
                run,
                job,
                step,
            };
            match self.github.look(&subject).await {
                Ok(Content::Log(log)) => found.logs.push((job, log)),
                Err(
                    error @ (PortError::Offline | PortError::Busy { .. } | PortError::NotSent(_)),
                ) => return Err(no_job(&error)),
                // The few lines near the error are there. They must not wait for a log that
                // never comes, and the others would hardly come either.
                Err(PortError::NoAnswer(_)) => break,
                _ => {}
            }
        }
        Ok(())
    }
}

fn something_else() -> PortError {
    PortError::Other("GitHub answered something else than it was asked".into())
}

fn newest_attempt(work: &Work, checks: &[Check], run: u64) -> u32 {
    let its = checks.iter().filter(|check| check.run == Some(run));
    let shown = its.filter_map(|check| check.attempt).max();
    let ours = || {
        let ours = work.reruns.iter().find(|reruns| reruns.run == run)?;
        // It was the one that we replaced.
        Some(ours.attempt.saturating_add(1))
    };
    shown.or_else(ours).unwrap_or(1)
}

/// Whether the point is a run whose file or jobs failed without a check of their own.
fn is_whole_run(checks: &[Check], name: &str, run: Option<u64>, job: Option<u64>) -> bool {
    let has_check = |check: &Check| check.name == name && check.run == run;
    run.is_some() && job.is_none() && !checks.iter().any(has_check)
}

/// The failed checks that this one has become.
fn failed_now(checks: &[Check], name: &str, run: Option<u64>, job: Option<u64>) -> Vec<Open> {
    let has_failed =
        |check: &&Check| matches!(check.state, CheckState::Failed | CheckState::TimedOut);
    let named = checks.iter().filter(|check| check.name == name);
    let mut now: Vec<&Check> = named.filter(has_failed).collect();
    if now.iter().any(|check| check.run == run) {
        now.retain(|check| check.run == run);
    }
    if now.iter().any(|check| check.job == job) {
        now.retain(|check| check.job == job);
    }
    let points = now.into_iter().map(|check| Open::Check {
        name: check.name.clone(),
        run: check.run,
        job: check.job,
    });
    points.collect()
}

/// The first failed jobs, in the order of the checks: the run, the job and its step.
fn with_log(found: &OnGitHub) -> Vec<(u64, u64, Option<u32>)> {
    let mut all: Vec<(u64, u64, Option<u32>)> = Vec::new();
    for point in found.checks.iter().flat_map(|(_, now)| now) {
        let Open::Check { run, job, .. } = point else {
            continue;
        };
        let whys = found.failures.iter().filter(|(id, _)| Some(*id) == *run);
        for (id, why) in whys {
            let jobs = why.jobs.iter();
            for one in jobs.filter(|one| job.is_none_or(|job| job == one.id)) {
                if all.iter().all(|(_, job, _)| *job != one.id) {
                    all.push((*id, one.id, one.step.as_ref().map(|step| step.number)));
                }
            }
        }
    }
    all.truncate(MOST_JOBS);
    all
}
