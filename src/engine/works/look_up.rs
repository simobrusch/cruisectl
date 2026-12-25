//! Finds out what a step did whose end nobody has heard of. It changes nothing,
//! and whatever it can't tell is unclear.

use super::deeds::{ask, result_of};
use super::outside::Failure;
use super::shelf::Hub;
use crate::domain::work::{Found, Merged, Step, StepRecord, WorkPlace, Yield};
use crate::domain::{Person, Pr, PrId, PrState, Sha, Verdict};
use crate::ports::{self, GitHubAsk, Sent};
use crate::store::SavedWork;

pub(super) async fn look_up(hub: &Hub, saved: &SavedWork, record: &StepRecord) -> Found {
    let look = Look { hub, saved, record };
    match record.step {
        Step::Open => look.at_the_pr().await,
        Step::AskCopilot => look.at_the_review().await,
        Step::Describe | Step::Rerun { .. } => look.at_the_deed(None).await,
        _ => look.in_the_folder().await,
    }
}

struct Look<'a> {
    hub: &'a Hub,
    saved: &'a SavedWork,
    record: &'a StepRecord,
}

impl Look<'_> {
    async fn in_the_folder(&self) -> Found {
        let place = self.saved.work.place();
        let _folder = self.hub.folder(&place).await;
        match self.hub.outside.folders.is_quiet(&place).await {
            Ok(true) => {}
            _ => return Found::Unclear,
        }
        let found = match self.record.step {
            Step::Folder => self.for_the_folder(&place).await,
            Step::Commit => self.for_the_commit(&place).await,
            Step::Push => self.for_the_push(&place).await,
            Step::MergeMain => self.for_the_merge(&place).await,
            // Nothing shows whether these came to their end, so they are done
            // again. What an agent has changed is still there.
            _ => Ok(Found::NotDone),
        };
        found.unwrap_or(Found::Unclear)
    }

    async fn for_the_folder(&self, place: &WorkPlace) -> Result<Found, Failure> {
        let start = self.hub.outside.folders.find(place).await?;
        Ok(start.map_or(Found::NotDone, |start| {
            Found::Done(Yield::Folder {
                base: start.base,
                tree: start.tree,
            })
        }))
    }

    /// The newest commit before the step. Before the first one, that is the
    /// start of the branch.
    fn head(&self) -> Option<&Sha> {
        let head = self.record.before.head.as_ref();
        head.or(self.saved.work.base.as_ref())
    }

    async fn for_the_commit(&self, place: &WorkPlace) -> Result<Found, Failure> {
        let newest = self.hub.outside.folders.newest(place).await?;
        let head = self.head();
        // With a second parent, it has finished a merge.
        let is_child = newest.parents.first() == head;
        let has_files = Some(&newest.tree) == self.record.before.tree.as_ref();
        Ok(if Some(&newest.commit) == head {
            Found::NotDone
        } else if head.is_some() && is_child && has_files {
            Found::Done(Yield::Commit(Some(newest.commit)))
        } else {
            Found::Unclear
        })
    }

    async fn for_the_push(&self, place: &WorkPlace) -> Result<Found, Failure> {
        let remote = self.hub.outside.folders.remote(place).await?;
        Ok(match (remote, &self.record.before.head) {
            (Some(remote), Some(head)) if remote == *head => Found::Done(Yield::Pushed(remote)),
            (Some(remote), _) if Some(&remote) != self.saved.work.pushed.as_ref() => {
                Found::ForeignCommit
            }
            _ => Found::NotDone,
        })
    }

    /// A merge that is only half done counts as not done.
    async fn for_the_merge(&self, place: &WorkPlace) -> Result<Found, Failure> {
        let newest = self.hub.outside.folders.newest(place).await?;
        let head = self.head();
        let is_merge = newest.parents.first() == head && newest.parents.len() == 2;
        Ok(if Some(&newest.commit) == head {
            Found::NotDone
        } else if head.is_some() && is_merge {
            Found::Done(Yield::MergedMain(Merged::Done {
                commit: newest.commit,
                tree: newest.tree,
            }))
        } else {
            Found::Unclear
        })
    }

    /// Lets GitHub look for the deed of this step. With `since`, it was sent at
    /// that time.
    async fn at_the_deed(&self, since: Option<jiff::Timestamp>) -> Found {
        let Ok(asked) = ask(self.hub, self.saved, self.record).await else {
            return Found::Unclear;
        };
        let sent = Sent { since, id: None };
        let hands = &self.hub.outside.hands;
        let repo = &self.saved.work.repo;
        match hands.find_out(&asked.me, &asked.deed, &sent).await {
            Ok(ports::Found::Made(made)) => {
                result_of(self.record.step, repo, made).map_or(Found::Unclear, Found::Done)
            }
            Ok(ports::Found::NotMade(_)) => Found::NotDone,
            Ok(ports::Found::Unclear) | Err(_) => Found::Unclear,
        }
    }

    async fn at_the_pr(&self) -> Found {
        let found = self.at_the_deed(None).await;
        let Found::Done(Yield::Opened(id)) = &found else {
            return found;
        };
        match self.pr(id).await.map(|pr| pr.state) {
            Some(PrState::Open) => found,
            Some(PrState::Closed(_) | PrState::Merged(_)) => Found::ClosedPr(id.clone()),
            None => Found::Unclear,
        }
    }

    /// Reads this pull request by itself, whatever state it is in.
    async fn pr(&self, id: &PrId) -> Option<Pr> {
        let ask = GitHubAsk {
            changed: vec![id.clone()],
            whole: true,
            ..GitHubAsk::default()
        };
        let fetched = self.hub.outside.github.fetch(&ask).await.ok()?;
        let prs = fetched.data?.prs;
        prs.into_iter().find(|pr| pr.id == *id)
    }

    /// Copilot can also have been asked by somebody else or by a rule of the
    /// repo. A second request would only cost more.
    async fn at_the_review(&self) -> Found {
        let work = &self.saved.work;
        let (Some(id), Some(head)) = (&work.pr, &self.record.before.head) else {
            return Found::Unclear;
        };
        let Some(pr) = self.pr(id).await else {
            return Found::Unclear;
        };
        let is_for_head = |commit: &Option<Sha>| commit.as_ref() == Some(head);
        let mut theirs = pr
            .reviewers
            .iter()
            .filter(|review| is_copilot(&review.person));
        if theirs.any(|review| review.verdict == Verdict::Waiting || is_for_head(&review.commit)) {
            return Found::Done(Yield::Nothing);
        }
        let sent = self.saved.beside.sent.as_ref();
        let sent = sent.filter(|sent| sent.step == Step::AskCopilot && is_for_head(&sent.head));
        match sent {
            Some(sent) => self.at_the_deed(sent.since).await,
            None => Found::NotDone,
        }
    }
}

fn is_copilot(person: &Person) -> bool {
    let has_name = |text: &str| text.to_ascii_lowercase().contains("copilot");
    has_name(&person.id) || has_name(&person.name)
}
