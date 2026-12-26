//! What GitHub has in the demo. All times count back from `now`.

mod changes;
pub(super) mod deeds;
mod deployments;
mod diffs;
mod failures;
mod plans;
mod prs;
mod pulls;
mod runs;
mod talk;
mod workflows;

use jiff::Timestamp;

use super::data::{ago, key};
use crate::domain::{Content, Job, Person, PrId, Repo, RepoRight, Run, Subject};
use crate::ports::{GitHubData, PortError};

const REPO: &str = "shop/billing-api";
const MAIN: &str = "main";
/// Another repo of the team, with another default branch.
const SHOP: &str = "shop/web-shop";
const TRUNK: &str = "trunk";
const PAGE: &str = "https://github.com/shop/billing-api";
/// GitHub's own app, which reports the jobs of GitHub Actions as checks.
const ACTIONS: u64 = 15368;

/// All of it, with what the user did there.
pub(super) struct Site {
    pub data: GitHubData,
    talks: talk::Talks,
}

pub(super) fn site(now: Timestamp) -> Site {
    let runs = runs::runs(now);
    let talks = talk::all(now);
    Site {
        data: GitHubData {
            me: Some(alex()),
            repos: vec![repo(REPO, MAIN, now), repo(SHOP, TRUNK, now)],
            prs: prs::prs(now, &runs, &talks),
            runs,
        },
        talks,
    }
}

fn repo(id: &str, default_branch: &str, now: Timestamp) -> Repo {
    Repo {
        id: id.into(),
        default_branch: Some(default_branch.into()),
        right: RepoRight::Write,
        synced_at: Some(now),
        knows_prs: true,
        quick_environments: Vec::new(),
    }
}

/// What a click on the subject shows. It knows only what is in `site`.
pub(super) fn look(at: &Subject, site: &Site) -> Result<Content, PortError> {
    let data = &site.data;
    let content = match at {
        Subject::Changes(pr) => {
            find(data, pr).and_then(|pr| Some(Content::Changes(changes::of(pr)?)))
        }
        Subject::Talk(pr) => find(data, pr).map(|pr| Content::Talk(talk::of(pr, &site.talks))),
        Subject::MergePlan(pr) => find(data, pr).map(|pr| Content::MergePlan(plans::merge(pr))),
        Subject::NewPr { repo, branch } => {
            is_ours(repo).then(|| Content::NewPr(plans::new_pr(branch, &data.prs)))
        }
        Subject::Failure { repo, run, attempt } => {
            let run = find_run(data, repo, *run).filter(|run| run.attempt == *attempt);
            run.map(|run| Content::Failure(failures::of(run)))
        }
        Subject::Log {
            repo,
            run,
            job,
            step,
        } => {
            let run = find_run(data, repo, *run);
            let mut jobs = run.into_iter().flat_map(Run::known_jobs);
            let job = jobs.find(|known| known.id == *job);
            let has_step = |job: &&Job| {
                step.is_none_or(|number| job.steps.iter().any(|step| step.number == number))
            };
            let job = job.filter(has_step);
            job.map(|job| Content::Log(failures::log(job)))
        }
        Subject::Workflows { repo } => workflows::all(repo).map(Content::Workflows),
        Subject::Inputs { repo, workflow, .. } => {
            workflows::inputs(repo, *workflow).map(Content::Inputs)
        }
        Subject::Deployments { repo, run } => {
            let run = find_run(data, repo, *run);
            run.map(|run| Content::Deployments(deployments::of(run)))
        }
        Subject::Work(_) => None,
    };
    content.ok_or_else(|| PortError::Refused("The demo doesn't have this.".into()))
}

pub(super) fn find<'a>(data: &'a GitHubData, id: &PrId) -> Option<&'a crate::domain::Pr> {
    data.prs.iter().find(|pr| pr.id == *id)
}

fn find_run<'a>(data: &'a GitHubData, repo: &str, id: u64) -> Option<&'a Run> {
    let mut runs = data.runs.iter();
    runs.find(|run| run.repo == repo && run.id == id)
}

fn is_ours(repo: &str) -> bool {
    repo == REPO
}

fn pr_id(number: u32) -> PrId {
    PrId {
        repo: REPO.into(),
        number,
    }
}

/// GitHub knows the team by other IDs than Jira.
fn person(login: &str, name: &str) -> Person {
    Person {
        id: format!("github-{login}"),
        name: name.into(),
    }
}

fn alex() -> Person {
    person("alex", "Alex")
}

fn lena() -> Person {
    person("lena", "Lena")
}

fn jonas() -> Person {
    person("jonas", "Jonas")
}

fn copilot() -> Person {
    person("copilot", "Copilot")
}
