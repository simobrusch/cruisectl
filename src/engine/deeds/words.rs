//! How deeds read in the log and in messages.

use crate::domain::{Ask, Deed, LogEntry, Made, PrId, RerunWhat, ReviewKind, Sha};
use crate::engine::text::{Label, one_line};
use crate::ports::{LoginProblem, PortError};

/// How every deed begins in the log. It tells them from changes in Jira, also in
/// old entries, so it can't change.
const ON_GITHUB: &str = "GitHub: ";
/// So many letters of a commit are enough to tell it from others.
const SHORT: usize = 7;

/// The result of a deed whose answer got lost, if nobody could find out more.
const UNCLEAR: &str = "GitHub didn't answer, so it's unclear whether this worked. Look at it on \
    GitHub.";
pub const UNCLEAR_AT_STOP: &str = "The engine stopped before GitHub had answered, so it's unclear \
    whether this worked. Look at it on GitHub.";
const PENDING: &str = "GitHub took this, but it isn't done yet. Look at it again in a moment.";
const SSO: &str = "The organization wants you to log in through it first.";

/// How a deed ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    Made(Made),
    /// Surely nothing was changed.
    Not(PortError),
    /// Nobody could find out.
    Unclear,
}

pub fn is_on_github(what: &str) -> bool {
    what.starts_with(ON_GITHUB)
}

/// Whether nobody knows if this deed was made.
pub fn is_unclear(entry: &LogEntry) -> bool {
    entry.is_unknown() || [UNCLEAR, UNCLEAR_AT_STOP].contains(&entry.result.as_str())
}

pub fn unchanged(why: &str) -> String {
    format!("Nothing was changed. {why}")
}

/// What the log says.
pub fn result(end: &End, label: &Label) -> String {
    match end {
        End::Made(Made::Done | Made::Merged(_) | Made::Started(_)) => "ok".into(),
        End::Made(made) => one_line(&message(made, label)),
        // The text has a link that is as good as a login for a while.
        End::Not(PortError::Login {
            problem: LoginProblem::Sso,
            ..
        }) => unchanged(SSO),
        End::Not(why) => one_line(&unchanged(&why.to_string())),
        End::Unclear => UNCLEAR.into(),
    }
}

/// What the user reads after a deed that worked.
pub fn message(made: &Made, label: &Label) -> String {
    let target = label.target.as_deref().unwrap_or_default();
    match made {
        Made::Done | Made::Merged(_) | Made::Started(_) => label.done.clone(),
        Made::Opened(id) => one_line(&format!("Opened {id}.")),
        Made::Queued => format!("GitHub merges {target} when its turn comes."),
        Made::Pending => PENDING.into(),
    }
}

/// The question before a second try, since the first one may have worked.
pub fn ask_again(ask: Ask, label: &Label) -> Ask {
    let what = label.what.trim_start_matches(ON_GITHUB);
    let target = label.target.as_deref().unwrap_or_default();
    let warn = |question: String| {
        format!(
            "Nobody knows whether this worked the last time: {what}, {target}. Look at it on \
             GitHub first. If you send it again, it may happen twice.\n{question}"
        )
    };
    match ask {
        Ask::Yes(question) => Ask::Yes(warn(question)),
        Ask::Word { question, word } => Ask::Word {
            question: warn(question),
            word,
        },
    }
}

/// Never has a text that the user wrote.
pub fn label(deed: &Deed) -> Label {
    let (what, target, done) = match deed {
        Deed::Link { pr, .. } | Deed::ForgetLink { pr } => {
            ("link".into(), pr.to_string(), "Linked".into())
        }
        Deed::Answer { pr, .. } => ("mark a remark".into(), pr.to_string(), "Marked".into()),
        Deed::Comment { pr, .. } => ("comment".into(), pr.to_string(), "Commented on".into()),
        Deed::Reply { pr, .. } => ("answer".into(), pr.to_string(), "Answered on".into()),
        Deed::Resolve { pr, resolved, .. } => {
            let (what, done) = if *resolved {
                ("resolve a conversation", "Resolved a conversation on")
            } else {
                ("reopen a conversation", "Reopened a conversation on")
            };
            (what.into(), pr.to_string(), done.into())
        }
        Deed::Open {
            repo,
            branch,
            base,
            draft,
            ..
        } => {
            let what = if *draft { "a draft" } else { "a pull request" };
            let target = format!("{repo}: {branch} into {base}");
            let done = format!("Opened {what} in");
            (format!("open {what}"), target, done)
        }
        Deed::Describe { pr, .. } => (
            "change the description".into(),
            pr.to_string(),
            "Changed the description of".into(),
        ),
        Deed::Merge { pr, head, .. } => ("merge".into(), at(pr, head), "Merged".into()),
        Deed::Review { .. }
        | Deed::SetDraft { .. }
        | Deed::AskReviewers { .. }
        | Deed::AskCopilot { .. } => of_review(deed),
        Deed::Rerun { .. } | Deed::Cancel { .. } | Deed::Start { .. } | Deed::Deploy { .. } => {
            of_run(deed)
        }
    };
    Label {
        what: one_line(&format!("{ON_GITHUB}{what}")),
        done: one_line(&format!("{done} {target}.")),
        target: Some(one_line(&target)),
    }
}

fn of_review(deed: &Deed) -> (String, String, String) {
    match deed {
        Deed::Review {
            pr, head, verdict, ..
        } => {
            let (what, done) = match verdict {
                ReviewKind::Approve => ("approve", "Approved"),
                ReviewKind::RequestChanges => ("request changes", "Requested changes on"),
                ReviewKind::Comment => ("review", "Reviewed"),
            };
            (what.into(), at(pr, head), done.into())
        }
        Deed::SetDraft { pr, head, draft } => {
            let (what, done) = if *draft {
                ("turn back into a draft", "Turned back into a draft:")
            } else {
                ("send to the team", "Sent to the team:")
            };
            (what.into(), at(pr, head), done.into())
        }
        Deed::AskReviewers { pr, head, people } => {
            let people = people.join(", ");
            let done = format!("Asked {people} to review");
            (format!("ask {people} for a review"), at(pr, head), done)
        }
        Deed::AskCopilot { pr, head, .. } => (
            "ask Copilot for a review".into(),
            at(pr, head),
            "Asked Copilot to review".into(),
        ),
        _ => of_run(deed),
    }
}

fn of_run(deed: &Deed) -> (String, String, String) {
    match deed {
        Deed::Rerun {
            repo,
            run,
            attempt,
            what,
        } => {
            let what = match what {
                RerunWhat::All => "all jobs".into(),
                RerunWhat::Failed => "the failed jobs".into(),
                RerunWhat::Job(job) => format!("job {job}"),
            };
            let done = format!("Started {what} again:");
            (
                format!("start {what} again"),
                run_at(repo, *run, *attempt),
                done,
            )
        }
        Deed::Cancel { repo, run, attempt } => (
            "cancel".into(),
            run_at(repo, *run, *attempt),
            "Cancelled".into(),
        ),
        Deed::Start {
            repo,
            workflow,
            branch,
            ..
        } => {
            let target = format!("{repo} on {branch}");
            let what = format!("start workflow {workflow}");
            (what, target, "Started a workflow in".into())
        }
        Deed::Deploy {
            repo,
            run,
            attempt,
            environments,
            approve,
            ..
        } => {
            let names: Vec<&str> = environments.iter().map(|(_, name)| name.as_str()).collect();
            let names = names.join(", ");
            let (what, done) = if *approve {
                ("approve", "Approved")
            } else {
                ("reject", "Rejected")
            };
            let target = run_at(repo, *run, *attempt);
            (
                format!("{what} {names}"),
                target,
                format!("{done} {names} for"),
            )
        }
        _ => Default::default(),
    }
}

fn at(pr: &PrId, head: &Sha) -> String {
    let head: String = head.0.chars().take(SHORT).collect();
    format!("{pr} at {head}")
}

fn run_at(repo: &str, run: u64, attempt: u32) -> String {
    format!("run {run} of {repo}, attempt {attempt}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::samples::deeds;

    #[test]
    fn the_log_names_the_target_but_no_text_of_the_user() {
        for deed in deeds() {
            let label = label(&deed);
            let target = label.target.expect("a target");
            assert!(target.contains("shop/pay"), "{target}");
            assert!(is_on_github(&label.what), "{}", label.what);
            let all = format!("{} {target} {}", label.what, label.done);
            for text in ["Thanks!", "Almost there", "Closes PAY-1", "staging", "Go "] {
                assert!(!all.contains(text), "{all}");
            }
        }
    }

    #[test]
    fn the_link_of_a_login_is_not_in_the_log() {
        let why = PortError::Login {
            problem: LoginProblem::Sso,
            text: "Open https://github.com/orgs/shop/sso?x=1 and try again.".into(),
        };
        let result = result(&End::Not(why), &label(&deeds()[3]));

        assert_eq!(result, format!("Nothing was changed. {SSO}"));
    }

    #[test]
    fn a_result_that_nobody_knows_is_never_taken_for_a_known_one() {
        let label = label(&deeds()[3]);
        let entry = |result: String| LogEntry {
            at: jiff::Timestamp::UNIX_EPOCH,
            actor: crate::domain::Actor::Me,
            what: label.what.clone(),
            target: label.target.clone(),
            result,
            id: None,
            stage: crate::domain::Stage::Finished,
            site: None,
        };
        let unclear = [UNCLEAR, UNCLEAR_AT_STOP, LogEntry::UNKNOWN_ON_GITHUB];
        for text in unclear {
            assert!(is_unclear(&entry(text.into())), "{text}");
        }
        for end in [End::Made(Made::Done), End::Not(PortError::Offline)] {
            assert!(!is_unclear(&entry(result(&end, &label))), "{end:?}");
        }
        assert!(is_unclear(&entry(result(&End::Unclear, &label))));
    }
}
