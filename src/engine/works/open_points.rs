//! What GitHub says about the open points of a pull request, right before an agent is told
//! of them.

use super::deeds::no_job;
use super::outside::{Failure, NoJob};
use super::words::Words;
use crate::domain::work::{MOST_CHECKS, MOST_JOBS, Open, Work};
use crate::domain::{
    Check, CheckState, Content, Failure as WhyFailed, Log, Pr, PrId, PrState, Subject, Talk, newest,
};
use crate::ports::PortError;

const OTHER_COMMIT: &str =
    "GitHub shows another newest commit than the one that was pushed from here";

#[derive(Default)]
pub(super) struct OnGitHub {
    /// Each check that is open for the work, and what it is now. A rerun has given its jobs
    /// new IDs, and with nothing beside it, it hasn't failed any more.
    pub checks: Vec<(Open, Vec<Open>)>,
    /// Checks that nobody has looked at, since an order has no room for more. They come with
    /// the next round.
    pub later: Vec<Open>,
    pub failures: Vec<(u64, WhyFailed)>,
    pub logs: Vec<(u64, Log)>,
    /// `None` if no comment is open.
    pub talk: Option<Talk>,
}

impl OnGitHub {
    /// The points to tell an agent of, instead of those that are open for the work.
    pub fn now(&self, told: &[Open]) -> Vec<Open> {
        let checks = |point: &Open| self.checks.iter().find(|(old, _)| old == point);
        let read = told.iter().filter(|point| !self.later.contains(point));
        let now = read.map(|point| match checks(point) {
            Some((_, now)) => now.clone(),
            None => vec![point.clone()],
        });
        now.flatten().collect()
    }

    /// Those of `told` that no agent hears of if it doesn't hear of `missing`.
    pub fn not_told(&self, told: &[Open], missing: &[Open]) -> Vec<Open> {
        let is_missing = |point: &Open| {
            if self.later.contains(point) {
                return true;
            }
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
        let needs_github = has_checks || has_remarks;
        let Some(pr) = work.pr.as_ref() else {
            let why = "nobody knows which pull request it is about".into();
            let again = false;
            return if needs_github {
                Err(Failure { why, again }.into())
            } else {
                Ok(found)
            };
        };
        let shown = self.github.pr(pr).await;
        if matches!(&shown, Ok(Some(shown)) if shown.state != PrState::Open) {
            return Err(NoJob::Closed(pr.clone()));
        }
        // What the user or our reviewer wants can be done without an answer.
        if !needs_github {
            return Ok(found);
        }
        if has_checks {
            let shown = shown.map_err(|error| no_job(&error))?;
            self.add_checks(&mut found, work, shown, told).await?;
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
        shown: Option<Pr>,
        told: &[Open],
    ) -> Result<(), NoJob> {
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
            let mut runs: Vec<u64> = Vec::new();
            for one in &now {
                // Of one that nobody may read, once is enough too.
                if let Open::Check { run: Some(run), .. } = one
                    && !asked.contains(run)
                    && !runs.contains(run)
                {
                    runs.push(*run);
                }
            }
            // The first check always fits, or nobody would ever be told of it.
            if !asked.is_empty() && asked.len() + runs.len() > MOST_CHECKS {
                found.later.push(point.clone());
                continue;
            }
            runs.truncate(MOST_CHECKS);
            for run in runs {
                asked.push(run);
                let attempt = newest_attempt(work, &checks, run);
                self.add_failure(found, work, run, attempt).await?;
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

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::domain::fixtures::{at, key};
    use crate::domain::work::{Reruns, WorkId};
    use crate::domain::{FailedJob, FailedStep, Need};

    fn point(run: u64, job: Option<u64>) -> Open {
        Open::Check {
            name: "ci".into(),
            run: Some(run),
            job,
        }
    }

    fn failed(run: u64, job: u64) -> Check {
        Check {
            name: "ci".into(),
            workflow: None,
            workflow_id: None,
            event: None,
            pr: None,
            app: None,
            run: Some(run),
            attempt: Some(1),
            state: CheckState::Failed,
            need: Need::Optional,
            job: Some(job),
            url: None,
            at: None,
        }
    }

    /// Two workflows can have jobs with the same name.
    #[test]
    fn of_checks_with_one_name_the_agent_hears_of_the_one_that_is_open() {
        let all = [failed(1, 11), failed(1, 12), failed(2, 21), failed(2, 22)];
        let now = |run, job| failed_now(&all, "ci", Some(run), Some(job));
        assert_eq!(now(1, 12), [point(1, Some(12))]);
        // It ran again, so its job has another ID.
        assert_eq!(now(2, 9), [point(2, Some(21)), point(2, Some(22))]);
        // A new run has taken its place.
        assert_eq!(now(9, 9).len(), 4);
        assert_eq!(failed_now(&all, "other", Some(1), Some(11)), []);
    }

    /// A rerun of the failed jobs leaves the others at their old attempt.
    #[test]
    fn the_newest_attempt_of_a_run_is_read() {
        let mut work = work();
        let at = |attempt| Check {
            attempt: Some(attempt),
            ..failed(1, u64::from(attempt))
        };
        assert_eq!(newest_attempt(&work, &[at(1), at(3), at(2)], 1), 3);
        assert_eq!(newest_attempt(&work, &[at(3)], 2), 1);
        // None of its jobs has a check, but we have started it again.
        work.reruns = vec![Reruns {
            run: 2,
            times: 1,
            attempt: 1,
        }];
        assert_eq!(newest_attempt(&work, &[at(3)], 2), 2);
    }

    #[test]
    fn only_a_point_without_a_job_or_a_check_is_a_whole_run() {
        let all = [failed(1, 11)];
        let is_whole = |run, job| is_whole_run(&all, "ci", run, job);
        assert!(is_whole(Some(2), None));
        // The job was replaced.
        assert!(!is_whole(Some(2), Some(21)));
        assert!(!is_whole(Some(1), None));
        // The check of another service.
        assert!(!is_whole(None, None));
    }

    fn work() -> Work {
        let id = WorkId(Uuid::nil());
        let branch = "feat/pay-1".into();
        Work::new(id, key("PAY-1"), "shop/pay".into(), branch, at(1))
    }

    #[test]
    fn the_log_of_each_failed_job_is_read_once() {
        let job = |id| FailedJob {
            id,
            name: "ci".into(),
            step: (id == 12).then(|| FailedStep {
                number: 4,
                name: "Test".into(),
            }),
            finding: None,
            lacks_notes: false,
            log: Log::default(),
        };
        let why = |jobs: &[u64]| WhyFailed {
            jobs: jobs.iter().copied().map(job).collect(),
            is_workflow_broken: false,
            is_running: false,
            missing: None,
        };
        let open = |point: Open| (point.clone(), vec![point]);
        let found = OnGitHub {
            checks: vec![
                open(point(1, Some(12))),
                open(point(2, None)),
                open(point(1, Some(12))),
            ],
            failures: vec![(1, why(&[11, 12])), (2, why(&[21, 22]))],
            ..OnGitHub::default()
        };
        let logs = [(1, 12, Some(4)), (2, 21, None), (2, 22, None)];
        assert_eq!(with_log(&found), logs);
    }

    #[test]
    fn a_check_was_told_if_one_of_its_new_ones_was() {
        let old = point(1, Some(1));
        let new = [point(2, Some(1)), point(2, Some(2))];
        let found = OnGitHub {
            checks: vec![(old.clone(), new.to_vec())],
            ..OnGitHub::default()
        };
        let conflict = Open::Conflict(Vec::new());
        let told = [old.clone(), conflict.clone()];
        assert_eq!(found.not_told(&told, &new[..1]), []);
        assert_eq!(found.not_told(&told, &new), [old]);
        let both = [conflict.clone()];
        assert_eq!(found.not_told(&told, &both), [conflict]);
    }
}
