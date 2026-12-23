//! What needs a yes, or a typed word, before it happens on GitHub.

use super::{Consent, Deed, RerunWhat};
use crate::domain::{Cleanliness, MergeMethod, Pr, PrId, ReviewKind, Run, Sha, Snapshot};

/// So many letters of a commit are enough to tell it from others.
const SHORT: usize = 7;
const NOBODY_KNOWS: &str = " Nobody knows whether it is clean.";

/// What the user has to do first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Yes(String),
    /// The user types the word, so that no single key is enough.
    Word {
        question: String,
        word: String,
    },
}

impl Ask {
    /// A yes is never enough where a word is wanted, and no word is no answer.
    pub fn is_met_by(&self, consent: &Consent) -> bool {
        match (self, consent) {
            (Self::Yes(_), Consent::Yes) => true,
            (Self::Word { word, .. }, Consent::Typed(typed)) => {
                let word = word.trim();
                !word.is_empty() && typed.trim() == word
            }
            _ => false,
        }
    }
}

/// The question to ask before the deed, or `None` if it stays on this computer.
/// Everything else can be seen by others and can't be taken back.
pub fn question(deed: &Deed, s: &Snapshot) -> Option<Ask> {
    let text = match deed {
        Deed::Link { .. } | Deed::ForgetLink { .. } | Deed::Answer { .. } => return None,
        Deed::Deploy {
            repo,
            run,
            head,
            environments,
            approve: true,
            ..
        } => return Some(deployment(&run_name(repo, *run, s), head, environments)),
        Deed::Deploy {
            repo,
            run,
            head,
            environments,
            approve: false,
            ..
        } => {
            let (names, run, at) = (names(environments), run_name(repo, *run, s), short(head));
            format!("Reject {names} for {run} at {at}? That ends the run.")
        }
        Deed::Comment { pr, .. } => format!("Post this comment on {}?", pr_name(pr, s)),
        Deed::Reply { pr, .. } => format!("Post this answer on {}?", pr_name(pr, s)),
        Deed::Resolve { pr, resolved, .. } => {
            let what = if *resolved { "Resolve" } else { "Reopen" };
            format!("{what} this conversation on {}?", pr_name(pr, s))
        }
        Deed::Review {
            pr,
            head,
            verdict,
            lines,
            ..
        } => review(pr, head, *verdict, lines.len(), s),
        Deed::Open {
            repo,
            branch,
            base,
            draft,
            ..
        } => {
            let draft = if *draft { "a draft" } else { "a pull request" };
            format!("Open {draft} in {repo}, from {branch} into {base}?")
        }
        Deed::SetDraft { pr, head, draft } => {
            let (pr, at) = (pr_name(pr, s), short(head));
            if *draft {
                format!("Turn {pr} back into a draft?")
            } else {
                format!("Send {pr} at {at} to the team? Its reviewers get a message.")
            }
        }
        Deed::AskReviewers { pr, head, people } => {
            let (people, pr, at) = (people.join(", "), pr_name(pr, s), short(head));
            format!("Ask {people} to review {pr} at {at}? They get a message.")
        }
        Deed::AskCopilot { pr, head, .. } => {
            let (pr, at) = (pr_name(pr, s), short(head));
            format!("Ask Copilot to review {pr} at {at}? That can cost money.")
        }
        Deed::Describe { pr, .. } => {
            format!("Change our part of the description of {}?", pr_name(pr, s))
        }
        Deed::Merge {
            pr, head, method, ..
        } => merge(pr, head, *method, s),
        Deed::Rerun {
            repo, run, what, ..
        } => {
            let what = match what {
                RerunWhat::All => "all jobs",
                RerunWhat::Failed => "the failed jobs",
                RerunWhat::Job(_) => "this job",
            };
            format!("Run {what} of {} again?", run_name(repo, *run, s))
        }
        Deed::Cancel { repo, run, .. } => format!("Cancel {}?", run_name(repo, *run, s)),
        Deed::Start { repo, branch, .. } => {
            format!("Start this workflow in {repo} on {branch}?")
        }
    };
    Some(Ask::Yes(text))
}

fn deployment(run: &str, head: &Sha, environments: &[(u64, String)]) -> Ask {
    let (word, at) = (names(environments), short(head));
    Ask::Word {
        question: format!("Let {run} at {at} go to {word}? Type {word} to go on."),
        word,
    }
}

fn names(environments: &[(u64, String)]) -> String {
    let names: Vec<&str> = environments.iter().map(|(_, name)| name.as_str()).collect();
    names.join(", ")
}

fn review(pr: &PrId, head: &Sha, verdict: ReviewKind, notes: usize, s: &Snapshot) -> String {
    let (pr, at) = (pr_name(pr, s), short(head));
    let with = match notes {
        0 => String::new(),
        1 => " with 1 note".into(),
        notes => format!(" with {notes} notes"),
    };
    match verdict {
        ReviewKind::Approve => format!("Approve {pr} at {at}{with}?"),
        ReviewKind::RequestChanges => format!("Request changes on {pr} at {at}{with}?"),
        ReviewKind::Comment => format!("Send this review of {pr} at {at}{with}?"),
    }
}

/// It also says what speaks against it, since nobody can take a merge back.
fn merge(id: &PrId, head: &Sha, method: MergeMethod, s: &Snapshot) -> String {
    let (name, at) = (pr_name(id, s), short(head));
    let how = match method {
        MergeMethod::Merge => "with a merge commit",
        MergeMethod::Squash => "as one commit",
        MergeMethod::Rebase => "commit by commit",
    };
    let Some(pr) = find(id, s) else {
        return format!("Merge {name} at {at} {how}?{NOBODY_KNOWS}");
    };
    let doubt = match &pr.clean {
        _ if pr.head != *head => " It has newer commits.",
        Cleanliness::Clean(clean) if clean == head => "",
        Cleanliness::NotClean { .. } => " It isn't clean.",
        Cleanliness::Clean(_) | Cleanliness::Unknown(_) => NOBODY_KNOWS,
    };
    format!("Merge {name} at {at} into {} {how}?{doubt}", pr.base)
}

fn find<'a>(id: &PrId, s: &'a Snapshot) -> Option<&'a Pr> {
    s.prs.iter().find(|pr| pr.id == *id)
}

/// With its title, so that a wrong number is noticed.
fn pr_name(id: &PrId, s: &Snapshot) -> String {
    match find(id, s) {
        Some(pr) => format!("{id} \"{}\"", pr.title),
        None => id.to_string(),
    }
}

fn run_name(repo: &str, id: u64, s: &Snapshot) -> String {
    let named = |run: &Run| format!("{} on {}", run.workflow, run.branch);
    let mut runs = s.runs.iter();
    let run = runs.find(|run| run.repo == repo && run.id == id);
    run.map_or_else(|| format!("run {id} of {repo}"), named)
}

fn short(sha: &Sha) -> String {
    sha.0.chars().take(SHORT).collect()
}
