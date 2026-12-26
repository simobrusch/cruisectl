//! What the works of the automatic loop say. None of another site counts here.

use super::index::Index;
use super::{WorkItem, item_of_pr, work_item};
use crate::domain::work::{Phase, WorkView};
use crate::domain::{ItemRef, Snapshot};

/// The works of the site that is shown and that aren't over.
pub(super) fn open_works(s: &Snapshot) -> impl Iterator<Item = &WorkView> {
    let works = s.works.iter().flatten();
    works.filter(|work| !work.phase.is_over() && s.is_same_site(work.account.as_ref()))
}

/// Works that do nothing until the user acts.
pub(super) fn held_works(s: &Index) -> Vec<WorkItem> {
    let reason = |work: &WorkView| {
        let trouble = work.trouble.clone();
        let hold = || work.hold.as_ref().map(ToString::to_string);
        let is_clean = work.phase == Phase::Clean;
        let clean = || is_clean.then(|| "ready for the team".to_string());
        trouble.or_else(hold).or_else(clean)
    };
    items(s, reason)
}

pub(super) fn works_under_way(s: &Index) -> Vec<WorkItem> {
    items(s, |work| match work.phase {
        Phase::Doing(step) if work.is_under_way() && work.wait.is_none() => Some(step.to_string()),
        _ => None,
    })
}

pub(super) fn works_waiting(s: &Index) -> Vec<WorkItem> {
    items(s, |work| match (work.phase, &work.wait) {
        (Phase::Queued, _) => Some("waits to begin".into()),
        (Phase::WithTeam, _) => Some("with the team".into()),
        (Phase::Doing(_) | Phase::Checking, Some(wait)) => Some(wait.why.to_string()),
        (Phase::Checking, None) => Some("waiting for GitHub".into()),
        _ => None,
    })
}

fn items(s: &Index, reason: impl Fn(&WorkView) -> Option<String>) -> Vec<WorkItem> {
    let works = open_works(s).filter_map(|work| {
        let reason = reason(work)?;
        Some(work_item(item_of_work(s, work), reason, work.since))
    });
    works.collect()
}

/// A work is shown as its pull request is, and before there is one as its story. If neither
/// is here, it stands for itself.
pub(super) fn item_of_work(s: &Index, work: &WorkView) -> ItemRef {
    let pr = work.pr.as_ref();
    let pr = pr.and_then(|id| s.prs.iter().find(|pr| pr.id == *id));
    match (pr, s.story(&work.story)) {
        (Some(pr), _) => item_of_pr(s, pr),
        (None, Some(story)) => ItemRef::Story(story.key.clone()),
        (None, None) => ItemRef::Work(work.id),
    }
}
