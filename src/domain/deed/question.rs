//! What needs a yes, or a typed word, before it happens on GitHub.

use std::iter::once;

use super::{Consent, Deed, Errand, RerunWhat};
use crate::clean::clean;
use crate::domain::{Cleanliness, MergeMethod, Pr, PrId, ReviewKind, Run, Sha, Snapshot};

/// So many letters of a commit are enough to tell it from others.
const SHORT: usize = 7;
/// So many characters of a name still leave room for the question around it.
const LONGEST: usize = 60;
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
    #[must_use]
    pub fn map(self, change: impl FnOnce(String) -> String) -> Self {
        match self {
            Self::Yes(question) => Self::Yes(change(question)),
            Self::Word { question, word } => Self::Word {
                question: change(question),
                word,
            },
        }
    }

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

/// One question for the deed and for what follows it.
pub fn question_about(errand: &Errand, s: &Snapshot) -> Option<Ask> {
    let first = question(&errand.deed, s)?;
    let Some(then) = &errand.then else {
        return Some(first);
    };
    // All that can follow needs only a yes.
    let Ask::Yes(second) = question(then, s)? else {
        return None;
    };
    Some(first.map(|text| format!("{text}\nAfter that: {second}")))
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
            approve,
            ..
        } => {
            let run = format!("{} at {}", run_name(repo, *run, s), short(head));
            if *approve {
                let is_quick = is_quick(repo, environments, s);
                return Some(deployment(&run, environments, is_quick));
            }
            format!(
                "Reject {} for {run}? That ends the run.",
                names(environments)
            )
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
            let (branch, base) = (quoted(branch), quoted(base));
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
            let (people, pr, at) = (list(people.iter()), pr_name(pr, s), short(head));
            format!("Ask {people} to review {pr} at {at}? They get a message.")
        }
        Deed::AskCopilot { pr, head, .. } => {
            let (pr, at) = (pr_name(pr, s), short(head));
            format!("Ask Copilot to review {pr} at {at}? That can cost money.")
        }
        Deed::Describe { pr, .. } => {
            format!("Change our part of the description of {}?", pr_name(pr, s))
        }
        Deed::DeleteBranch { pr, branch, head } => {
            let (branch, at) = (quoted(branch), short(head));
            format!("Delete the branch {branch} of {} at {at}?", pr_name(pr, s))
        }
        Deed::Merge {
            pr, head, method, ..
        } => merge(pr, head, *method, s),
        Deed::Rerun {
            repo, run, what, ..
        } => rerun(repo, *run, *what, s),
        Deed::Cancel {
            repo,
            run,
            force: true,
            ..
        } => format!(
            "Force {} to end? Its jobs can't clean up then.",
            run_name(repo, *run, s)
        ),
        Deed::Cancel { repo, run, .. } => format!("Cancel {}?", run_name(repo, *run, s)),
        Deed::Start {
            repo,
            workflow,
            branch,
            inputs,
        } => start(repo, *workflow, branch, inputs, s),
    };
    Some(Ask::Yes(text))
}

/// The user types the names as they are shown.
fn deployment(run: &str, environments: &[(u64, String)], is_quick: bool) -> Ask {
    let question = format!("Let {run} go to {}?", names(environments));
    if is_quick {
        return Ask::Yes(question);
    }
    let words = environments.iter().map(|(_, name)| one_line(name));
    let word = words.collect::<Vec<_>>().join(", ");
    Ask::Word {
        question: format!("{question} Type {word} to go on."),
        word,
    }
}

/// Whether the user has set that a yes is enough for all of these.
fn is_quick(repo: &str, environments: &[(u64, String)], s: &Snapshot) -> bool {
    let known = s.repos.iter().find(|known| known.id == repo);
    let quick = known.map_or(&[][..], |repo| &repo.quick_environments);
    !environments.is_empty() && environments.iter().all(|(_, name)| quick.contains(name))
}

fn names(environments: &[(u64, String)]) -> String {
    list(environments.iter().map(|(_, name)| name))
}

fn list<'a>(names: impl Iterator<Item = &'a String>) -> String {
    names
        .map(|name| quoted(name))
        .collect::<Vec<_>>()
        .join(", ")
}

fn one_line(name: &str) -> String {
    let name = clean(name);
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A name that somebody else may have chosen. It can't look like a part of the
/// question, whatever is in it.
fn quoted(name: &str) -> String {
    let line = one_line(name).replace('"', "'");
    match line.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("\"{}\u{2026}\"", &line[..end]),
        None => format!("\"{line}\""),
    }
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
    format!(
        "Merge {name} at {at} into {} {how}?{doubt}",
        quoted(&pr.base)
    )
}

fn find<'a>(id: &PrId, s: &'a Snapshot) -> Option<&'a Pr> {
    s.prs.iter().find(|pr| pr.id == *id)
}

/// With its title, so that a wrong number is noticed.
fn pr_name(id: &PrId, s: &Snapshot) -> String {
    match find(id, s) {
        Some(pr) => format!("{id} {}", quoted(&pr.title)),
        None => id.to_string(),
    }
}

fn run_name(repo: &str, id: u64, s: &Snapshot) -> String {
    let named = |run: &Run| format!("{} on {}", quoted(&run.workflow), quoted(&run.branch));
    known_run(repo, id, s).map_or_else(|| format!("run {id} of {repo}"), named)
}

fn known_run<'a>(repo: &str, id: u64, s: &'a Snapshot) -> Option<&'a Run> {
    let mut runs = s.runs.iter();
    runs.find(|run| run.repo == repo && run.id == id)
}

/// A newer commit isn't part of it, whatever the user expects.
fn rerun(repo: &str, id: u64, what: RerunWhat, s: &Snapshot) -> String {
    let known = known_run(repo, id, s);
    let what = match what {
        RerunWhat::All => "all jobs".into(),
        RerunWhat::Failed => "the failed jobs".into(),
        RerunWhat::Job(id) => {
            let mut jobs = known.iter().flat_map(|run| run.known_jobs());
            let job = jobs.find(|job| job.id == id);
            let job = job.map(|job| format!("the job {}", quoted(&job.name)));
            let job = job.unwrap_or_else(|| "this job".into());
            format!("{job} and those that need it")
        }
    };
    let at = known.map(|run| format!(", {}", short(&run.head)));
    format!(
        "Run {what} of {} again? It uses the same commit as before{}.",
        run_name(repo, id, s),
        at.unwrap_or_default()
    )
}

/// With all values, each whole and on a line of its own.
fn start(
    repo: &str,
    workflow: u64,
    branch: &str,
    inputs: &[(String, String)],
    s: &Snapshot,
) -> String {
    let series = workflow.to_string();
    let mut runs = s.runs.iter();
    let run = runs.find(|run| run.repo == repo && run.series == series);
    let name = run.map_or_else(|| "this workflow".into(), |run| quoted(&run.workflow));
    let first = format!("Start {name} in {repo} on {}?", quoted(branch));
    let values = inputs.iter().map(|(name, value)| {
        let value = one_line(value).replace('"', "'");
        format!("{}: \"{value}\"", quoted(name))
    });
    let lines: Vec<String> = once(first).chain(values).collect();
    lines.join("\n")
}

fn short(sha: &Sha) -> String {
    sha.0.chars().take(SHORT).collect()
}
