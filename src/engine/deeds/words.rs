//! How deeds read in the log and in messages.

use jiff::{SignedDuration, Timestamp};

use super::known::Past;
use crate::domain::{Ask, Deed, Made, MadeItem, PrId, RerunWhat, ReviewKind, Sha};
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
pub const ON_ITS_WAY: &str = "This is still on its way. Wait for its answer.";
const SSO: &str = "The organization wants you to log in through it first.";

/// How a deed ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    Made(Made),
    /// This try surely changed nothing. An earlier one still can have.
    Not(PortError),
    /// Whoever looked for it on GitHub knows that it isn't there, for this reason.
    Absent(String),
    /// Nobody could find out.
    Unclear,
}

pub fn is_on_github(what: &str) -> bool {
    what.starts_with(ON_GITHUB)
}

pub fn unchanged(why: &str) -> String {
    format!("Nothing was changed. {why}")
}

/// Why this try did nothing. An earlier one may have worked, and nobody may take
/// this for a word about that.
pub fn refused(why: &str, past: Past) -> String {
    if past.is_open() {
        format!("This wasn't sent again. {why} Nobody knows yet whether the first try worked.")
    } else {
        unchanged(why)
    }
}

/// What the log says.
pub fn result(end: &End, label: &Label) -> String {
    match end {
        End::Made(Made::Done | Made::Commented(_) | Made::Merged(_) | Made::Started(_)) => {
            "ok".into()
        }
        End::Made(made) => one_line(&message(made, label)),
        // The text has a link that is as good as a login for a while.
        End::Not(PortError::Login {
            problem: LoginProblem::Sso,
            ..
        }) => unchanged(SSO),
        End::Not(why) => one_line(&unchanged(&why.to_string())),
        End::Absent(why) => one_line(&unchanged(why)),
        End::Unclear => UNCLEAR.into(),
    }
}

/// What the user reads after a deed that worked.
pub fn message(made: &Made, label: &Label) -> String {
    let target = label.target.as_deref().unwrap_or_default();
    match made {
        Made::Done | Made::Commented(_) | Made::Merged(_) | Made::Started(_) => label.done.clone(),
        Made::Opened(id) => one_line(&format!("Opened {id}.")),
        Made::Queued => format!("GitHub merges {target} when its turn comes."),
        Made::Pending(_) => PENDING.into(),
    }
}

/// What a deed has made, if it can be opened.
pub fn item(deed: &Deed, made: &Made) -> Option<MadeItem> {
    match (deed, made) {
        (_, Made::Opened(pr)) => Some(MadeItem::Pr(pr.clone())),
        (Deed::Start { repo, .. }, Made::Started(Some(id))) => Some(MadeItem::Run {
            repo: repo.clone(),
            id: *id,
        }),
        (Deed::Comment { pr, .. } | Deed::Reply { pr, .. }, Made::Commented(id)) => {
            Some(MadeItem::Comment {
                pr: pr.clone(),
                id: id.clone(),
            })
        }
        _ => None,
    }
}

/// What became of a deed that should follow another one, for the end of its
/// message.
pub fn what_followed(end: &End, label: &Label) -> String {
    match end {
        End::Made(made) => message(made, label),
        End::Not(PortError::Login {
            problem: LoginProblem::Sso,
            ..
        }) => not_followed(label, SSO),
        End::Not(why) => not_followed(label, &why.to_string()),
        End::Absent(why) => not_followed(label, why),
        End::Unclear => format!(
            "But nobody knows whether this worked: {}. Look at it on GitHub.",
            what(label)
        ),
    }
}

fn not_followed(label: &Label, why: &str) -> String {
    format!("But this didn't work: {}. {why}", what(label))
}

/// The user has agreed to it, but it stayed here.
pub fn not_sent(label: &Label, why: &str) -> String {
    let text = format!("This wasn't sent: {}. {why}", what(label));
    text.trim_end().into()
}

fn what(label: &Label) -> &str {
    label.what.trim_start_matches(ON_GITHUB)
}

/// The question with what is known of the same deed from before.
pub fn with_past(ask: Ask, deed: &Deed, past: Past, now: Timestamp) -> Ask {
    let label = label(deed);
    let target = label.target.as_deref().unwrap_or_default();
    let warning = match past {
        Past::None => return ask,
        Past::Unclear => format!(
            "Nobody knows whether this worked the last time: {}, {target}. Look at it on GitHub \
             first. If you send it again, it may happen twice.",
            what(&label)
        ),
        Past::Taken => format!(
            "GitHub has this already and may still do it: {}, {target}. Look at it on GitHub \
             first. If you send it again, it may happen twice.",
            what(&label)
        ),
        Past::JustMade(at) => {
            let (done, again) = same(deed);
            let ago = ago(now.duration_since(at));
            format!("The same {done} {ago}. {again} again?")
        }
    };
    ask.map(|question| format!("{warning}\n{question}"))
}

/// How it reads that the same was done, and that it would be done again.
fn same(deed: &Deed) -> (&'static str, &'static str) {
    match deed {
        Deed::Comment { .. } => ("comment was posted", "Post it"),
        Deed::Reply { .. } => ("answer was posted", "Post it"),
        Deed::Review { .. } => ("review was sent", "Send it"),
        Deed::Start { .. } => ("workflow was started", "Start it"),
        Deed::Deploy { .. } => ("decision was sent", "Send it"),
        _ => ("change was made", "Make it"),
    }
}

fn ago(passed: SignedDuration) -> String {
    let (seconds, minutes) = (passed.as_secs(), passed.as_mins());
    match (minutes, seconds) {
        (..=0, ..=1) => "a moment ago".into(),
        (..=0, _) => format!("{seconds} seconds ago"),
        (1, _) => "a minute ago".into(),
        _ => format!("{minutes} minutes ago"),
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
        Deed::DeleteBranch { pr, branch, .. } => (
            format!("delete the branch {branch}"),
            pr.to_string(),
            format!("Deleted the branch {branch} of"),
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
        Deed::Cancel {
            repo,
            run,
            attempt,
            force,
        } => (
            if *force { "force to cancel" } else { "cancel" }.into(),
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
    fn an_unclear_end_never_reads_like_a_known_one() {
        let label = label(&deeds()[3]);
        for text in [UNCLEAR, UNCLEAR_AT_STOP] {
            assert!(text.contains("it's unclear whether this worked"), "{text}");
        }
        assert_eq!(result(&End::Unclear, &label), UNCLEAR);
        for end in [End::Made(Made::Done), End::Not(PortError::Offline)] {
            assert!(!result(&end, &label).contains("unclear"), "{end:?}");
        }
    }

    #[test]
    fn the_time_since_the_same_deed_reads_as_a_person_would_say_it() {
        let after = |seconds| ago(SignedDuration::from_secs(seconds));
        let expected = [
            (-3, "a moment ago"),
            (1, "a moment ago"),
            (10, "10 seconds ago"),
            (59, "59 seconds ago"),
            (60, "a minute ago"),
            (599, "9 minutes ago"),
        ];
        for (seconds, text) in expected {
            assert_eq!(after(seconds), text);
        }
    }
}
