//! What needs a yes, or a typed word, before it happens on GitHub.

use std::borrow::Cow;

use super::{Consent, Deed, Errand, RerunWhat, StartNames};
use crate::clean::{clean, show_hidden};
use crate::domain::{
    BAR, Cleanliness, MergeMethod, MergeState, Pr, PrId, ReviewKind, Run, Sha, Snapshot,
};

/// So many letters of a commit are enough to tell it from others.
const SHORT: usize = 7;
/// So many characters of a name still leave room for the question around it.
const LONGEST: usize = 60;
/// Stands for a space that nobody would see.
const SPACE: &str = "<space>";
const NOBODY_KNOWS: &str = "Nobody knows whether it is clean.";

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
    let first = ask_about(&errand.deed, errand.start.as_ref(), s)?;
    let Some(then) = &errand.then else {
        return Some(with_doubts(first, &errand.deed, s));
    };
    // All that can follow needs only a yes.
    let Ask::Yes(second) = ask_about(then, None, s)? else {
        return None;
    };
    let both = first.map(|text| format!("{text}\nAfter that: {second}"));
    Some(with_doubts(both, &errand.deed, s))
}

/// The question to ask before the deed, or `None` if it stays on this computer.
/// Everything else can be seen by others and can't be taken back.
pub fn question(deed: &Deed, s: &Snapshot) -> Option<Ask> {
    ask_about(deed, None, s).map(|ask| with_doubts(ask, deed, s))
}

/// All that speaks against the deed, since others rely on it and nobody can take it back.
fn with_doubts(ask: Ask, deed: &Deed, s: &Snapshot) -> Ask {
    let (id, head, is_merge) = match deed {
        Deed::Merge { pr, head, .. } => (pr, head, true),
        Deed::SetDraft {
            pr,
            head,
            draft: false,
        } => (pr, head, false),
        _ => return ask,
    };
    let doubts = doubts(id, head, is_merge, s);
    ask.map(|text| {
        let doubts = doubts.iter().map(|doubt| format!("\n{doubt}"));
        text + &doubts.collect::<String>()
    })
}

fn doubts(id: &PrId, head: &Sha, is_merge: bool, s: &Snapshot) -> Vec<String> {
    let Some(pr) = find(id, s) else {
        return vec![NOBODY_KNOWS.into()];
    };
    if pr.head != *head {
        return vec!["It has newer commits.".into()];
    }
    let mut all = Vec::new();
    match &pr.clean {
        Cleanliness::Clean(clean) if clean == head => {}
        Cleanliness::NotClean { flaws, gaps } => {
            all.push("It isn't clean:".to_string());
            all.extend(flaws.iter().map(|flaw| point(&flaw)));
            all.extend(gaps.iter().map(|gap| point(&gap)));
        }
        Cleanliness::Clean(_) => all.push(NOBODY_KNOWS.into()),
        Cleanliness::Unknown(gaps) => {
            all.push("Nobody knows whether it is clean:".to_string());
            all.extend(gaps.iter().map(|gap| point(&gap)));
        }
    }
    // A draft can't be merged yet, and that is why it is sent.
    let (by, gaps) = match &pr.merge {
        MergeState::Blocked { by, gaps } if is_merge => (&by[..], &gaps[..]),
        MergeState::Unknown(gaps) if is_merge => (&[][..], &gaps[..]),
        _ => return all,
    };
    let mut against: Vec<_> = by.iter().map(|block| point(&block)).collect();
    against.extend(gaps.iter().map(|gap| point(&gap)));
    against.retain(|point| !all.contains(point));
    if !against.is_empty() {
        all.push("GitHub may refuse it:".into());
        all.extend(against);
    }
    all
}

fn point(what: &impl ToString) -> String {
    format!("- {}", one_line(&what.to_string()))
}

fn ask_about(deed: &Deed, start_names: Option<&StartNames>, s: &Snapshot) -> Option<Ask> {
    let text = match deed {
        Deed::Link { .. }
        | Deed::ForgetLink { .. }
        | Deed::Answer { .. }
        | Deed::ForgetAnswer { .. } => return None,
        Deed::Deploy {
            repo,
            run,
            attempt,
            head,
            environments,
            approve,
            ..
        } => {
            let run = attempt_in(repo, (*run, *attempt), s);
            let run = format!("{run} at {}", short(head));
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
        Deed::SetDraft { pr, head, draft } => set_draft(pr, head, *draft, s),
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
            repo,
            run,
            attempt,
            what,
        } => rerun(repo, (*run, *attempt), *what, s),
        Deed::Cancel {
            repo,
            run,
            attempt,
            force: true,
        } => format!(
            "Force {} to end? Its jobs can't clean up then.",
            run_at(repo, (*run, *attempt), s)
        ),
        Deed::Cancel {
            repo, run, attempt, ..
        } => format!("Cancel {}?", run_at(repo, (*run, *attempt), s)),
        Deed::Start {
            repo,
            workflow,
            branch,
            inputs,
        } => start(repo, *workflow, branch, inputs, start_names),
    };
    Some(Ask::Yes(text))
}

fn set_draft(pr: &PrId, head: &Sha, draft: bool, s: &Snapshot) -> String {
    let (pr, at) = (pr_name(pr, s), short(head));
    if draft {
        format!("Turn {pr} back into a draft?")
    } else {
        format!("Send {pr} at {at} to the team? Its reviewers get a message.")
    }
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

fn merge(id: &PrId, head: &Sha, method: Option<MergeMethod>, s: &Snapshot) -> String {
    let (name, at) = (pr_name(id, s), short(head));
    let base = find(id, s).map(|pr| quoted(&pr.base));
    let to = |word| {
        base.as_ref()
            .map_or(String::new(), |base| format!(" {word} {base}"))
    };
    let how = match method {
        Some(MergeMethod::Merge) => "with a merge commit",
        Some(MergeMethod::Squash) => "as one commit",
        Some(MergeMethod::Rebase) => "commit by commit",
        None => {
            let of = to("of");
            return format!(
                "Put {name} at {at} into the merge queue{of}? GitHub merges it when its turn comes."
            );
        }
    };
    format!("Merge {name} at {at}{} {how}?", to("into"))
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

/// With its repo, since the workflows of many repos have the same names.
fn run_in(repo: &str, id: u64, s: &Snapshot) -> String {
    let named = |run: &Run| {
        let (workflow, branch) = (quoted(&run.workflow), quoted(&run.branch));
        format!("{workflow} in {repo} on {branch}")
    };
    known_run(repo, id, s).map_or_else(|| format!("run {id} of {repo}"), named)
}

/// With its number too, since two runs of a workflow can be about the same commit. The
/// attempt is the one that the user decided about. GitHub never gets it, so we compare
/// it right before sending, and send nothing if there is a newer one by then.
fn attempt_in(repo: &str, (id, attempt): (u64, u32), s: &Snapshot) -> String {
    let run = run_in(repo, id, s);
    match known_run(repo, id, s) {
        Some(_) => format!("{run} (run {id}, attempt {attempt})"),
        None => format!("{run}, attempt {attempt}"),
    }
}

fn run_at(repo: &str, run: (u64, u32), s: &Snapshot) -> String {
    let at = known_run(repo, run.0, s).map(|run| format!(" at {}", short(&run.head)));
    attempt_in(repo, run, s) + &at.unwrap_or_default()
}

fn known_run<'a>(repo: &str, id: u64, s: &'a Snapshot) -> Option<&'a Run> {
    let mut runs = s.runs.iter();
    runs.find(|run| run.repo == repo && run.id == id)
}

/// A newer commit isn't part of it, whatever the user expects.
fn rerun(repo: &str, run: (u64, u32), what: RerunWhat, s: &Snapshot) -> String {
    let known = known_run(repo, run.0, s);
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
        attempt_in(repo, run, s),
        at.unwrap_or_default()
    )
}

/// Each value stands behind a bar, so that none can look like a part of the question,
/// however many rows it takes.
fn start(
    repo: &str,
    workflow: u64,
    branch: &str,
    inputs: &[(String, String)],
    names: Option<&StartNames>,
) -> String {
    let what = names.map_or_else(
        || format!("the workflow {workflow}"),
        |names| format!("{} ({})", quoted(&names.workflow), exact(&names.file)),
    );
    let mut lines = vec![format!("Start {what} in {repo} on {}?", exact(branch))];
    let value =
        |(name, value): &(String, String)| format!("{BAR}{}: {}", exact(name), exact(value));
    lines.extend(inputs.iter().map(value));
    let unset = names.map_or(&[][..], |names| &names.unset);
    if !unset.is_empty() {
        let unset: Vec<_> = unset.iter().map(|name| exact(name)).collect();
        lines.push(format!(
            "These have no value and aren't sent: {}.",
            unset.join(", ")
        ));
    }
    lines.join("\n")
}

/// The whole text so that two different ones never read the same. What can't be seen
/// has a name. That includes a space beside another one or at an end, because the
/// window breaks lines at spaces and shows only one.
fn exact(text: &str) -> String {
    let marked = text.replace('\\', r"\\").replace('"', "\\\"");
    let marked = marked.replace("<U+", r"\<U+").replace(SPACE, r"\<space>");
    let marked = show_hidden(&marked);
    let mut letters = marked.chars().peekable();
    let mut before = None;
    let mut shown = String::new();
    while let Some(c) = letters.next() {
        let is_between = !matches!(before, None | Some(' ')) && letters.peek().is_some();
        let part: Cow<str> = match c {
            ' ' if !is_between => SPACE.into(),
            '\n' => r"\n".into(),
            '\r' => r"\r".into(),
            '\t' => r"\t".into(),
            c if c.is_whitespace() && c != ' ' => format!("<U+{:04X}>", u32::from(c)).into(),
            c => c.to_string().into(),
        };
        shown.push_str(&part);
        before = Some(c);
    }
    format!("\"{shown}\"")
}

fn short(sha: &Sha) -> String {
    sha.0.chars().take(SHORT).collect()
}
