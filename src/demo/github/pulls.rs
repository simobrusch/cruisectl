//! What the user does with the pull requests of the demo.

use jiff::Timestamp;

use super::deeds::refused;
use super::{Site, plans, prs};
use crate::domain::{
    Deed, Made, MergeState, Person, Pr, PrId, PrState, Review, ReviewKind, Sha, Verdict,
};
use crate::ports::{GitHubData, PortError};

pub(super) fn make(deed: &Deed, site: &mut Site, now: Timestamp) -> Result<Made, PortError> {
    let data = &mut site.data;
    let me = data.me.clone();
    match deed {
        Deed::Open {
            repo,
            branch,
            base,
            title,
            draft,
            ..
        } => {
            let plan = plans::new_pr(branch, &data.prs);
            if !super::is_ours(repo) || plan.head.is_none() || plan.existing.is_some() {
                return Err(refused(
                    "The demo can't open a pull request for this branch.",
                ));
            }
            let last = data.prs.iter().map(|pr| pr.id.number).max().unwrap_or(0);
            let pr = Pr {
                base: base.clone(),
                draft: *draft,
                ..prs::opened(last + 1, title, branch, now)
            };
            let id = pr.id.clone();
            data.prs.push(pr);
            Ok(Made::Opened(id))
        }
        Deed::Review {
            pr, head, verdict, ..
        } => {
            let me = me.ok_or_else(|| refused("Nobody is logged in."))?;
            let verdict = match verdict {
                ReviewKind::Approve => Verdict::Approved,
                ReviewKind::RequestChanges => Verdict::ChangesRequested,
                ReviewKind::Comment => Verdict::Commented,
            };
            change(site, pr, head, now, |pr| {
                pr.reviewers.retain(|review| review.person.id != me.id);
                let commit = Some(pr.head.clone());
                pr.reviewers.push(prs::review(me, verdict, now, commit));
            })
        }
        Deed::SetDraft { pr, head, draft } => change(site, pr, head, now, |pr| pr.draft = *draft),
        Deed::AskReviewers { pr, head, people } => change(site, pr, head, now, |pr| {
            for name in people {
                let person = Person {
                    id: name.to_lowercase(),
                    name: name.clone(),
                };
                pr.reviewers.retain(|review| review.person.id != person.id);
                let is_team = name.contains('/');
                pr.reviewers.push(Review {
                    is_team,
                    ..prs::review(person, Verdict::Waiting, now, None)
                });
            }
        }),
        Deed::AskCopilot { .. } => Err(refused("The demo can't ask Copilot.")),
        Deed::Merge { pr, head, base, .. } => {
            let known = known(data, pr, head)?;
            if known.base != *base {
                return Err(refused(
                    "It goes into another branch now. Look at it again.",
                ));
            }
            if known.merge != MergeState::Ready {
                return Err(refused("This can't be merged yet."));
            }
            known.state = PrState::Merged(now);
            Ok(Made::Merged(known.head.clone()))
        }
        Deed::DeleteBranch { pr, branch, head } => {
            let mut prs = data.prs.iter();
            let is_it = |its: &&Pr| its.id == *pr && its.branch == *branch && its.head == *head;
            if prs.any(|its| is_it(&its) && its.is_merged()) {
                Ok(Made::Done)
            } else {
                Err(refused("This isn't merged."))
            }
        }
        _ => Err(refused("The demo can't do this yet.")),
    }
}

/// An open one that still has the commit that the user saw.
fn known<'a>(data: &'a mut GitHubData, id: &PrId, head: &Sha) -> Result<&'a mut Pr, PortError> {
    let mut prs = data.prs.iter_mut();
    prs.find(|pr| pr.id == *id && pr.is_open() && pr.head == *head)
        .ok_or_else(|| refused("The demo has no such open pull request."))
}

fn change(
    site: &mut Site,
    id: &PrId,
    head: &Sha,
    now: Timestamp,
    change: impl FnOnce(&mut Pr),
) -> Result<Made, PortError> {
    let run = site
        .data
        .runs
        .iter()
        .find(|run| run.pr.as_ref() == Some(id));
    let run = run.cloned();
    let pr = known(&mut site.data, id, head)?;
    change(pr);
    // Whether it can be merged follows from that.
    *pr = prs::judged(pr.clone(), run.as_ref(), &site.talks);
    pr.updated = now;
    Ok(Made::Done)
}
