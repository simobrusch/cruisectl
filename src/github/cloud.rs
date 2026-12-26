//! GitHub as the engine sees it. Every question and every deed has a file of its
//! own; this one only passes them on.

use std::future::{Ready, ready};

use async_trait::async_trait;
use jiff::Timestamp;

use super::client::Client;
use super::error::Failed;
use super::line::{WHOLE_READ_OF_USER, Whose};
use super::reader::{Hands, Reader};
use super::repos::{Lists, Watched};
use super::writing::WHOLE;
use super::{changes, deeds, deployments, failure, merge_plan, now, repos, talk, texts, workflows};
use crate::domain::{Content, Deed, Evidence, Made, Pr, PrId, Subject};
use crate::ports::{
    AboutRepo, DEED_LIMIT, Found, GitHub, GitHubAsk, GitHubFetched, GitHubHands, LOOK_LIMIT,
    LoginProblem, PortError, PrTexts, Sent, other_login,
};

/// The engine waits longer than all that a deed or a look can take here.
const _: () = assert!(WHOLE_READ_OF_USER.as_secs() + WHOLE.as_secs() < DEED_LIMIT.as_secs());
const _: () = assert!(WHOLE_READ_OF_USER.as_secs() < LOOK_LIMIT.as_secs());

/// The way to GitHub with one login.
#[derive(Debug)]
pub struct GitHubCloud {
    client: Client,
    lists: Lists,
}

impl GitHubCloud {
    pub fn new(client: Client, watched: Watched) -> Self {
        let lists = Lists::new(watched);
        Self { client, lists }
    }

    /// The settings changed, and the login is still the same.
    pub fn watch(&self, repos: Vec<String>, ai_reviewers: Vec<String>) {
        self.lists.watch(repos, ai_reviewers);
    }

    /// See [`Lists::could_gain`].
    pub fn could_gain(&self) -> bool {
        self.lists.could_gain()
    }

    fn reader(&self) -> Reader {
        Reader::new(self.client.clone())
    }

    async fn look_at(&self, on: &Reader, at: &Subject) -> Result<Content, Failed> {
        match at {
            Subject::Changes(pr) => changes::read(on, pr).await.map(Content::Changes),
            Subject::Talk(pr) => {
                let ai_reviewers = self.lists.ai_reviewers();
                talk::read(on, pr, &ai_reviewers).await.map(Content::Talk)
            }
            Subject::MergePlan(pr) => {
                let plan = merge_plan::read(on, &self.lists.watched(), pr).await;
                plan.map(Content::MergePlan)
            }
            Subject::NewPr { repo, branch } => {
                let plan = deeds::open::plan(on, repo, branch).await;
                plan.map(Content::NewPr)
            }
            Subject::Failure { repo, run, attempt } => {
                let read = failure::read(on, repo, *run, *attempt).await;
                read.map(Content::Failure)
            }
            Subject::Log {
                repo,
                run,
                job,
                step,
            } => {
                let log = failure::log(on, repo, *run, *job, *step).await;
                log.map(Content::Log)
            }
            Subject::Workflows { repo } => workflows::list(on, repo).await.map(Content::Workflows),
            Subject::Inputs {
                repo,
                workflow,
                branch,
            } => {
                let inputs = workflows::inputs(on, repo, *workflow, branch).await;
                inputs.map(Content::Inputs)
            }
            Subject::Deployments { repo, run } => {
                let waiting = deployments::read(on, repo, *run).await;
                waiting.map(Content::Deployments)
            }
        }
    }
}

#[async_trait]
impl GitHub for GitHubCloud {
    async fn fetch(&self, ask: &GitHubAsk) -> Result<GitHubFetched, PortError> {
        Ok(repos::fetch(&self.reader(), &self.lists, ask).await?)
    }

    async fn pr(&self, id: &PrId) -> Result<Option<Pr>, PortError> {
        let on = self.reader().until(Whose::Nobody.end());
        let now = now::read(&on, &self.lists.watched(), id).await?;
        Ok(now.map(|now| now.pr))
    }

    async fn pr_with_evidence(&self, id: &PrId) -> Result<Option<(Pr, Evidence)>, PortError> {
        let on = self.reader().until(Whose::Nobody.end());
        let now = now::read(&on, &self.lists.watched(), id).await?;
        Ok(now.map(|now| (now.pr, now.evidence)))
    }

    async fn look(&self, at: &Subject) -> Result<Content, PortError> {
        Ok(self.look_at(&self.reader().for_user(), at).await?)
    }

    async fn about_repo(&self, repo: &str) -> Result<AboutRepo, PortError> {
        Ok(deeds::about::read(&self.reader().for_user(), repo).await?)
    }

    async fn pr_texts(&self, pr: &PrId) -> Result<PrTexts, PortError> {
        Ok(texts::read(&self.reader().for_user(), pr).await?)
    }

    fn try_login_again(&self) {
        self.client.try_login_again();
        self.lists.read_all_soon();
    }
}

#[async_trait]
impl GitHubHands for GitHubCloud {
    async fn make(&self, me: &str, deed: &Deed) -> Result<Made, PortError> {
        let made = deeds::make(&Hands::new(&self.client, me), deed).await;
        made.map_err(of_change)
    }

    async fn find_out(&self, me: &str, deed: &Deed, sent: &Sent) -> Result<Found, PortError> {
        let reader = self.reader().for_user();
        if reader.me().id != me {
            return Err(other_login());
        }
        let found = deeds::find(&reader, deed, sent).await?;
        Ok(as_far_as_known(found, deed, sent))
    }

    async fn now(&self) -> Option<Timestamp> {
        self.client.now().await
    }
}

/// Without the time, nobody can tell a comment from one that was there before.
fn as_far_as_known(found: Found, deed: &Deed, sent: &Sent) -> Found {
    match found {
        _ if sent.since.is_none() && deed.is_sought_by_time() => Found::Unclear,
        found => found,
    }
}

/// For a change, only `NoAnswer` leaves open what happened, so nothing else may
/// become that.
impl From<Failed> for PortError {
    fn from(failed: Failed) -> Self {
        let text = failed.to_string();
        let login = |problem| Self::Login {
            problem,
            text: text.clone(),
        };
        match failed {
            Failed::Offline => Self::Offline,
            Failed::NoAnswer(_) => Self::NoAnswer(text),
            Failed::NotSent(_) => Self::NotSent(text),
            Failed::Login(_) => login(LoginProblem::Rejected),
            Failed::Sso { .. } => login(LoginProblem::Sso),
            Failed::Limit { until } => Self::Busy { until },
            Failed::Theirs(_) => Self::Theirs(text),
            Failed::MissingRight { .. }
            | Failed::NotFound
            | Failed::Conflict(_)
            | Failed::Refused(_)
            | Failed::Unreadable(_) => Self::Refused(text),
        }
    }
}

/// An answer to a change that makes no sense can come after GitHub made it. For
/// what is read before a change, there is [`Failed::before_change`].
fn of_change(failed: Failed) -> PortError {
    match failed {
        Failed::Unreadable(why) => PortError::NoAnswer(why),
        other => other.into(),
    }
}

/// What a file says that can't do its part yet.
pub(super) fn not_yet<T>() -> Ready<Result<T, Failed>> {
    ready(Err(Failed::NotSent("This is not available yet.".into())))
}

#[cfg(test)]
mod tests;
