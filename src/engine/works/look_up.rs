//! Finds out what a step did whose end nobody has heard of. It changes nothing,
//! and whatever it can't tell is unclear.

use super::deeds::{Asked, ask, no_look, result_of};
use super::outside::Failure;
use super::sent::sought;
use super::shelf::Hub;
use crate::clean::clean;
use crate::domain::work::{Found, Merged, Step, StepRecord, WorkPlace, Yield};
use crate::domain::{Person, Pr, PrId, PrState, Sha, Verdict};
use crate::ports::{self, Sent};
use crate::store::SavedWork;

const THEIRS: &str = "cruisectl can't tell whether its last text has reached the description of \
    the pull request, since somebody seems to have changed it meanwhile. It leaves the \
    description as it is now. Look at it on GitHub.";

const THEIR_TITLE: &str = "cruisectl can't tell whether its new title has reached the pull request, \
    since somebody seems to have changed it meanwhile. It leaves the title as it is now. Look at \
    it on GitHub.";

pub(super) async fn look_up(hub: &Hub, saved: &SavedWork, record: &StepRecord) -> Found {
    let look = Look { hub, saved, record };
    match record.step {
        Step::Open => look.at_the_pr().await,
        Step::AskCopilot => look.at_the_review().await,
        Step::Describe | Step::Retitle => look.at_the_text().await,
        Step::Rerun { .. } => look.at_the_deed(None).await,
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
            Ok(false) => return Found::Unclear,
            Err(failure) => return later(&failure),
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
        found.unwrap_or_else(|failure| later(&failure))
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
            if newest.open_merge.is_some() {
                // Only another try ends the merge, and it takes the same commit.
                return Ok(Found::NotDone);
            }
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
            // GitHub deletes the branch of a merged pull request.
            (None, _) if self.saved.work.pushed.is_some() => self.without_branch().await,
            _ => Found::NotDone,
        })
    }

    /// We have pushed the branch, and somebody has deleted it.
    async fn without_branch(&self) -> Found {
        let Some(id) = &self.saved.work.pr else {
            return Found::Unclear;
        };
        match self.pr(id).await {
            Ok(pr) if pr.state != PrState::Open => Found::ClosedPr(id.clone()),
            Ok(_) => Found::Unclear,
            Err(found) => found,
        }
    }

    /// A merge that is only half done counts as not done.
    async fn for_the_merge(&self, place: &WorkPlace) -> Result<Found, Failure> {
        let newest = self.hub.outside.folders.newest(place).await?;
        let head = self.head();
        let is_merge = newest.parents.first() == head && newest.parents.len() == 2;
        Ok(if Some(&newest.commit) == head {
            Found::NotDone
        } else if head.is_some() && is_merge {
            if let Some(merged) = newest.open_merge {
                // The user can have solved a conflict that we have left half written. That
                // would be undone, and only exactly our own files can be merged again.
                let is_ours = merged == newest.tree;
                return Ok(if is_ours {
                    Found::NotDone
                } else {
                    Found::Unclear
                });
            }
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
        match ask(self.hub, self.saved, self.record).await {
            Ok(asked) => self.seek(&asked, since).await,
            Err(failure) => failed(&failure),
        }
    }

    /// The same for a text that was saved before it was sent.
    async fn at_the_text(&self) -> Found {
        match sought(self.hub, self.saved, self.record).await {
            Ok(Some(text)) => match self.seek(&text.asked, text.since).await {
                // Nobody can have undone what never went out.
                Found::Done(Yield::Noted(_)) if text.is_unsent => Found::NotDone,
                found => found,
            },
            Ok(None) => Found::NotDone,
            Err(failure) => failed(&failure),
        }
    }

    async fn seek(&self, asked: &Asked, since: Option<jiff::Timestamp>) -> Found {
        let sent = Sent {
            since,
            earlier: self.saved.beside.earlier.clone(),
            ..Sent::default()
        };
        let hands = &self.hub.outside.hands;
        let repo = &self.saved.work.repo;
        match hands.find_out(&asked.me, &asked.deed, &sent).await {
            Ok(ports::Found::Made(made)) => {
                result_of(self.record.step, repo, made).map_or(Found::Unclear, Found::Done)
            }
            Ok(ports::Found::NotMade(_)) => Found::NotDone,
            // Our part is neither the one from before nor the new one, or somebody can have
            // put the old one back. Waiting doesn't change that, and the next text leaves the
            // words of others alone too.
            Ok(ports::Found::Unclear) if self.record.step == Step::Describe => {
                Found::Done(Yield::Noted(THEIRS.into()))
            }
            Ok(ports::Found::Unclear) if self.record.step == Step::Retitle => {
                Found::Done(Yield::Noted(THEIR_TITLE.into()))
            }
            Ok(ports::Found::Unclear) => Found::Unclear,
            Err(error) => no_look(&error),
        }
    }

    async fn at_the_pr(&self) -> Found {
        let found = self.at_the_text().await;
        let Found::Done(Yield::Opened(id)) = &found else {
            return found;
        };
        match self.pr(id).await {
            Ok(pr) if pr.state == PrState::Open => found,
            Ok(_) => Found::ClosedPr(id.clone()),
            Err(found) => found,
        }
    }

    /// Reads this pull request as it is now, whatever state it is in. Without it, the
    /// error says what that means for the step.
    async fn pr(&self, id: &PrId) -> Result<Pr, Found> {
        let read = self.hub.outside.github.pr(id).await;
        let pr = read.map_err(|error| no_look(&error))?;
        // That it is missing doesn't say whether somebody merged or closed it.
        pr.ok_or(Found::Unclear)
    }

    /// Copilot can also have been asked by somebody else or by a rule of the
    /// repo. A second request would only cost more.
    async fn at_the_review(&self) -> Found {
        let work = &self.saved.work;
        let (Some(id), Some(head)) = (&work.pr, &self.record.before.head) else {
            return Found::Unclear;
        };
        let pr = match self.pr(id).await {
            Ok(pr) => pr,
            Err(found) => return found,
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

/// The reason can have words of Git or a repo in it, and the user sees it.
fn failed(failure: &Failure) -> Found {
    Found::Failed {
        why: clean(&failure.why),
        again: failure.again,
    }
}

/// Whatever is wrong with the folder, it can be over in a while, such as a disk
/// that isn't there.
fn later(failure: &Failure) -> Found {
    Found::Failed {
        why: clean(&failure.why),
        again: true,
    }
}

fn is_copilot(person: &Person) -> bool {
    let has_name = |text: &str| text.to_ascii_lowercase().contains("copilot");
    has_name(&person.id) || has_name(&person.name)
}
