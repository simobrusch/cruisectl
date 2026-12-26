//! Why a deed can't go out, as far as the last data say so. GitHub has the last
//! word, but what we know is wrong must not even be sent.

use jiff::Timestamp;

use crate::domain::{Deed, Pr, PrId, RepoRight, Run, Snapshot};

/// The reason for the user, or `None` if nothing is known to be wrong.
pub fn objection(deed: &Deed, s: &Snapshot, now: Timestamp) -> Option<String> {
    let (pr, run) = (pr_of(deed, s), run_of(deed, s));
    if needs_write(deed) && lacks_write(repo_of(deed), s) {
        let repo = repo_of(deed);
        return Some(format!(
            "You may not do this in {repo}. It needs write access."
        ));
    }
    if let Some(id) = pr_id(deed).filter(|_| pr.is_none() && needs_open(deed)) {
        return Some(format!(
            "{id} isn't among the pull requests any more. Look at it on GitHub."
        ));
    }
    pr.and_then(|pr| about_pr(deed, pr))
        .or_else(|| run.and_then(|run| about_run(deed, run)))
        .or_else(|| about_branch(deed, s, true))
        .or_else(|| about_force(deed, s, now))
}

/// The same for a deed that follows another one. That one makes true what isn't
/// yet.
pub fn objection_to_next(next: &Deed, s: &Snapshot) -> Option<String> {
    let about_pr = pr_of(next, s).and_then(|pr| about_pr(next, pr));
    about_pr.or_else(|| about_branch(next, s, false))
}

/// A branch may only go with all that was merged of it, and never one that others
/// work on.
fn about_branch(deed: &Deed, s: &Snapshot, is_alone: bool) -> Option<String> {
    let Deed::DeleteBranch { pr: id, branch, .. } = deed else {
        return None;
    };
    let Some(pr) = pr_of(deed, s) else {
        return Some(format!(
            "{id} isn't among the pull requests any more. Delete the branch on GitHub."
        ));
    };
    if is_alone && !pr.is_merged() {
        return Some(format!("{id} isn't merged, so its branch stays."));
    }
    if *branch != pr.branch {
        return Some(format!("This isn't the branch of {id}."));
    }
    let known = s.repos.iter().find(|repo| repo.id == id.repo);
    match known.and_then(|repo| repo.default_branch.as_ref()) {
        Some(default) if default == branch => {
            Some("This is the default branch, so it stays.".into())
        }
        Some(_) => None,
        None => Some("Nobody knows which branch is the default one. Sync, then try again.".into()),
    }
}

fn about_force(deed: &Deed, s: &Snapshot, now: Timestamp) -> Option<String> {
    let Deed::Cancel {
        repo,
        run,
        attempt,
        force: true,
    } = deed
    else {
        return None;
    };
    let may_force = s.may_force(repo, *run, *attempt, now);
    (!may_force).then(|| {
        "Cancel it the usual way first. If it still runs a minute later, you can force it.".into()
    })
}

fn about_pr(deed: &Deed, pr: &Pr) -> Option<String> {
    let id = &pr.id;
    if needs_open(deed) && !pr.is_open() {
        let state = if pr.is_merged() { "merged" } else { "closed" };
        return Some(format!("{id} is already {state}."));
    }
    let is_new = deed.head().is_some_and(|head| *head != pr.head);
    is_new.then(|| format!("{id} has other commits now than those you saw. Look at it again."))
}

fn about_run(deed: &Deed, run: &Run) -> Option<String> {
    let (Deed::Rerun { attempt, .. } | Deed::Cancel { attempt, .. } | Deed::Deploy { attempt, .. }) =
        deed
    else {
        return None;
    };
    let is_same = *attempt == run.attempt && deed.head().is_none_or(|head| *head == run.head);
    (!is_same).then(|| {
        let (repo, id) = (&run.repo, run.id);
        format!("Run {id} of {repo} was started again meanwhile. Look at it again.")
    })
}

fn needs_open(deed: &Deed) -> bool {
    matches!(
        deed,
        Deed::Merge { .. }
            | Deed::SetDraft { .. }
            | Deed::AskReviewers { .. }
            | Deed::AskCopilot { .. }
            | Deed::Review { .. }
    )
}

/// Only what GitHub never lets anybody do without it. Others can be allowed for
/// the author too.
fn needs_write(deed: &Deed) -> bool {
    matches!(
        deed,
        Deed::Merge { .. }
            | Deed::DeleteBranch { .. }
            | Deed::Rerun { .. }
            | Deed::Cancel { .. }
            | Deed::Start { .. }
    )
}

fn lacks_write(repo: &str, s: &Snapshot) -> bool {
    let known = s.repos.iter().find(|known| known.id == repo);
    known
        .map_or(RepoRight::Unknown, |repo| repo.right)
        .may_write()
        == Some(false)
}

fn pr_of<'a>(deed: &Deed, s: &'a Snapshot) -> Option<&'a Pr> {
    let id = pr_id(deed)?;
    s.prs.iter().find(|pr| pr.id == *id)
}

fn run_of<'a>(deed: &Deed, s: &'a Snapshot) -> Option<&'a Run> {
    let (Deed::Rerun { repo, run, .. }
    | Deed::Cancel { repo, run, .. }
    | Deed::Deploy { repo, run, .. }) = deed
    else {
        return None;
    };
    let mut runs = s.runs.iter();
    runs.find(|known| known.repo == *repo && known.id == *run)
}

fn pr_id(deed: &Deed) -> Option<&PrId> {
    match deed {
        Deed::Link { pr, .. }
        | Deed::ForgetLink { pr }
        | Deed::Answer { pr, .. }
        | Deed::ForgetAnswer { pr, .. }
        | Deed::Comment { pr, .. }
        | Deed::Reply { pr, .. }
        | Deed::Resolve { pr, .. }
        | Deed::Review { pr, .. }
        | Deed::SetDraft { pr, .. }
        | Deed::AskReviewers { pr, .. }
        | Deed::AskCopilot { pr, .. }
        | Deed::Describe { pr, .. }
        | Deed::Retitle { pr, .. }
        | Deed::DeleteBranch { pr, .. }
        | Deed::Merge { pr, .. } => Some(pr),
        Deed::Open { .. }
        | Deed::Rerun { .. }
        | Deed::Cancel { .. }
        | Deed::Start { .. }
        | Deed::Deploy { .. } => None,
    }
}

fn repo_of(deed: &Deed) -> &str {
    match deed {
        Deed::Open { repo, .. }
        | Deed::Rerun { repo, .. }
        | Deed::Cancel { repo, .. }
        | Deed::Start { repo, .. }
        | Deed::Deploy { repo, .. } => repo,
        _ => pr_id(deed).map_or("", |pr| &pr.repo),
    }
}
