//! What the agent that wrote the code is told about the open points of its pull
//! request, and what its answers mean.
//!
//! Only `explains` and `task` of a [`FixOrder`] are instructions, and all of
//! these words are ours. Logs, comments and names come from other people, from
//! programs and from AIs, so they are in `data`, where an agent looks at them
//! and never obeys them.
//!
//! A comment that a colleague wrote is never in an order, not even next to one of
//! an AI. But whoever may write to a repository can change the comment of an AI on
//! GitHub, and it still counts as its own: a [`Remark`](crate::domain::Remark)
//! knows its author, not who changed it last.
//!
//! An answer settles little. [`Settled::Fixed`] and [`Settled::Rejected`] are
//! claims until the next review, and a point without an answer stays open.
//! Whether nothing is left, only
//! [`ReviewAnswer::is_settled`](crate::domain::review::ReviewAnswer::is_settled)
//! says.

mod answers;
mod checks;
mod comments;
mod log;
#[cfg(test)]
mod tests;
mod words;

use std::collections::HashSet;

use serde_json::{Map, Value, json};

use super::Open;
use crate::clean::{clean, clean_lines};
use crate::domain::review::{About, AiFinding, FindingState, ReviewAnswer, Weight};
use crate::domain::{Failure, Log, RemarkId, Sha, Talk};

pub use answers::{FixAnswers, NoAnswers, answers_shape, read_answers, settle_findings};
use checks::FailedCheck;
pub use checks::MOST_JOBS;
use comments::Comment;
pub use words::NO_ANSWERS;

/// An agent does better with a few comments at a time. The rest stays open and
/// comes with the next round.
const MOST_COMMENTS: usize = 50;
/// In bytes, of all comments in one order. With more, an agent loses sight of the
/// first ones.
const MOST_OF_COMMENTS: usize = 64 * 1024;
/// The rest comes with the next round too.
pub const MOST_CHECKS: usize = 50;
/// Of the files in conflict. Most of the others have marks that an agent can look for.
const MOST_FILES: usize = 200;

/// What the engine has read about the points.
#[derive(Clone, Copy)]
pub struct PointFacts<'a> {
    /// The commit that the checks and the review are about.
    pub head: &'a Sha,
    /// Why runs failed at their newest attempt, by the ID of the run.
    pub failures: &'a [(u64, Failure)],
    /// The whole logs of the steps that failed, by the ID of the job. A [`Failure`]
    /// has only a few lines near the error, and of many failed jobs only the first
    /// ones have any, but an agent gets up to 200. So read each log by itself. A job
    /// that isn't here is told with the few lines, and that they are few.
    pub logs: &'a [(u64, Log)],
    /// `None` if nobody could read it.
    pub talk: Option<&'a Talk>,
    /// The newest review of our own.
    pub review: Option<&'a ReviewAnswer>,
    /// The comments of other AIs that the user wants to be fixed.
    pub wanted: &'a [RemarkId],
    /// The criteria that the reviewer got.
    pub criteria: &'a [String],
    /// Blanks the secrets that cruisectl knows. Every text goes through it
    /// before it is cut here, so that no half of one is left. Whoever has cut a
    /// text before has to do the same.
    pub hide: &'a dyn Fn(&str) -> String,
}

/// It holds confidential text, so it has no `Debug`.
#[derive(Clone, PartialEq)]
pub struct FixOrder {
    /// Empty if there is nothing to tell. Then don't start an agent for it.
    pub data: Map<String, Value>,
    /// What each part of `data` is, one line for each.
    pub explains: String,
    /// What to do about them, and how to answer.
    pub task: String,
    /// The comments that the agent has to answer, by their number in the order,
    /// from 1. [`read_answers`] needs them.
    pub asked: Vec<Open>,
    /// The points that aren't in the order. They stay open.
    pub not_told: Vec<(Open, NotTold)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotTold {
    /// Nobody has read what it says, or it isn't there any more.
    NotRead,
    /// The agent has nothing to do about it. That doesn't mean that all is well with
    /// it: it can wait for the next review, or for the user to decide who is right.
    Settled,
    /// A colleague wrote it. Only the user can answer.
    Colleague,
    /// Only the title or the description of the pull request is wrong. See [`needs_code`].
    Description,
    /// GitHub sees a conflict, but the merge hasn't begun, so nothing is there to
    /// solve. Merge the main branch first.
    NotMerged,
    /// There are too many for one round.
    TooMany,
    /// An order of the user or a weakened check. This order doesn't tell those.
    Elsewhere,
}

/// The order for the points that the agent is told about. Take them from
/// `before.told` of the step, so that the answers fit.
///
/// The small findings of our reviewer go along if there is anything to do at all. Nobody
/// starts an agent for them alone.
pub fn fix_order(told: &[Open], known: &PointFacts) -> FixOrder {
    let texts = Texts { hide: known.hide };
    let mut not_told = Vec::new();
    let mut comments = Vec::new();
    let mut checks = Vec::new();
    let mut files: Vec<&str> = Vec::new();
    let mut named = HashSet::new();
    let mut unmerged = None;
    for (index, point) in told.iter().enumerate() {
        if told[..index].contains(point) {
            continue;
        }
        let comment = match point {
            Open::Check { .. } if checks.len() == MOST_CHECKS => Err(NotTold::TooMany),
            Open::Check { name, run, job } => {
                checks.push(FailedCheck {
                    name,
                    run: *run,
                    job: *job,
                });
                continue;
            }
            Open::Conflict(some) => {
                if some.is_empty() {
                    unmerged = Some(point);
                }
                let some = some.iter().map(String::as_str);
                files.extend(some.filter(|file| named.insert(*file)));
                continue;
            }
            Open::Finding(id) => comments::finding(id, known, &texts),
            Open::Remark(id) => comments::remark(id, known, &texts),
            Open::Wish { .. } | Open::Undo { .. } | Open::Weakened(_) => Err(NotTold::Elsewhere),
        };
        match comment {
            Ok(comment) => comments.push((point.clone(), comment)),
            Err(why) => not_told.push((point.clone(), why)),
        }
    }
    let has_others = told.iter().any(|point| point.order().is_some());
    if has_others || !(checks.is_empty() && comments.is_empty() && files.is_empty()) {
        comments.extend(comments::small(known, &texts));
    }
    comments.sort_by_key(|(_, comment)| comment.rank);
    let later = comments.split_off(fitting(&comments)).into_iter();
    let later = later.filter(|(point, _)| told.contains(point));
    not_told.extend(later.map(|(point, _)| (point, NotTold::TooMany)));

    let mut order = Writer::default();
    if !checks.is_empty() {
        let checks = checks::told(&checks, known, &texts);
        order.add("failed_checks", checks, words::CHECKS, words::FIX_CHECKS);
    }
    if !comments.is_empty() {
        let numbered = (1_u64..).zip(&comments);
        let all = numbered.map(|(number, (_, comment))| comment.told(number));
        order.add(
            "comments",
            all.collect(),
            words::COMMENTS,
            words::FIX_COMMENTS,
        );
    }
    if !files.is_empty() {
        let files = conflicts(&files, &texts);
        order.add("conflicts", files, words::CONFLICTS, words::FIX_CONFLICTS);
    } else if let Some(point) = unmerged {
        not_told.push((point.clone(), NotTold::NotMerged));
    }
    let asked = comments.into_iter().map(|(point, _)| point);
    order.end(asked.collect(), not_told)
}

/// How many of the comments fit into one order. The first one always does, since
/// otherwise nobody would ever be told of it.
fn fitting(comments: &[(Open, Comment)]) -> usize {
    let mut size = 0;
    let fits = comments.iter().take(MOST_COMMENTS).take_while(|(_, one)| {
        size += one.size();
        size <= MOST_OF_COMMENTS
    });
    comments.len().min(fits.count().max(1))
}

/// Whether the files have to change because of a finding. One that is only about
/// the title or the description of the pull request is for the step that writes
/// them: the writer of the code can't change them. If a criterion isn't met
/// because of it, better words alone don't help.
pub fn needs_code(finding: &AiFinding) -> bool {
    finding.about == About::Code || finding.criterion.is_some()
}

/// Whether it is open and matters so little that no round begins for it.
fn is_small(finding: &AiFinding) -> bool {
    let is_open = matches!(finding.state, FindingState::Open | FindingState::Fixed(_));
    is_open && finding.weight == Weight::Low && finding.decision.is_none()
}

fn conflicts(files: &[&str], texts: &Texts) -> Value {
    let named = files.iter().take(MOST_FILES).map(|file| texts.line(file));
    let mut told = json!({ "files": named.collect::<Vec<_>>() });
    if files.len() > MOST_FILES {
        told["more"] = (files.len() - MOST_FILES).into();
    }
    told
}

#[derive(Default)]
struct Writer {
    data: Map<String, Value>,
    explains: String,
    tasks: Vec<&'static str>,
}

impl Writer {
    fn add(&mut self, name: &str, value: Value, explains: &str, task: &'static str) {
        self.data.insert(name.into(), value);
        self.explains.push_str(explains);
        self.tasks.push(task);
    }

    fn end(mut self, asked: Vec<Open>, not_told: Vec<(Open, NotTold)>) -> FixOrder {
        if !self.tasks.is_empty() {
            let is_asked = !asked.is_empty();
            self.tasks.insert(0, words::TASK);
            self.tasks.push(if is_asked {
                words::ANSWERS
            } else {
                words::NO_ANSWERS
            });
        }
        FixOrder {
            data: self.data,
            explains: self.explains,
            task: self.tasks.join("\n\n"),
            asked,
            not_told,
        }
    }
}

/// Makes text from outside fit for an order.
struct Texts<'a> {
    hide: &'a dyn Fn(&str) -> String,
}

impl Texts<'_> {
    /// Without signs that nobody sees and without secrets. Lines and tabs stay,
    /// since they matter in code.
    fn whole(&self, text: &str) -> String {
        let parts = text.split('\t').map(clean_lines);
        (self.hide)(&parts.collect::<Vec<_>>().join("\t"))
    }

    fn line(&self, text: &str) -> String {
        (self.hide)(&clean(text)).trim().to_owned()
    }

    /// So many characters of the text, and whether that is all of it.
    fn start(&self, text: &str, most: usize) -> (String, bool) {
        cut(self.whole(text).trim_end(), most)
    }

    fn start_of_line(&self, text: &str, most: usize) -> String {
        cut(&self.line(text), most).0
    }
}

fn cut(text: &str, most: usize) -> (String, bool) {
    match text.char_indices().nth(most) {
        Some((end, _)) => (format!("{}…", &text[..end]), false),
        None => (text.to_owned(), true),
    }
}
