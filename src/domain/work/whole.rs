//! All that belongs to a question. Its words have room for the start only, and the user has
//! to know the rest before they answer.

use super::{Change, Hold, LeftOver, Need, Open, Standstill};
use crate::domain::quote::without_quotes;
use crate::domain::{Readiness, ReadyAnswer};

impl Hold {
    /// The texts from outside that are a part of this question and that its words lack, or
    /// have only the beginning of.
    pub fn unsaid(&self) -> Vec<String> {
        match self {
            Self::Needs(need) => unsaid(texts(need), &need.to_string()),
            _ => Vec::new(),
        }
    }

    /// All that is open, each in a few words of ours, if the question doesn't name all of it.
    /// What the user wants in their own words is in [`Hold::unsaid`].
    pub fn details(&self) -> Vec<String> {
        let Self::Needs(need) = self else {
            return Vec::new();
        };
        let all = match need {
            Need::Unproven(gaps) => gaps.iter().map(ToString::to_string).collect(),
            Need::NotFinished { left, points } => details(left, points),
            Need::RoundsUsed(open) | Need::NotCleanWithTeam(open) | Need::Disputed(open) => {
                named(open.iter())
            }
            Need::NoProgress { sign, open } => {
                // The question says that this is done.
                let is_undone =
                    |open: &&Open| *sign == Standstill::Undone && matches!(open, Open::Undo { .. });
                named(open.iter().filter(|open| !is_undone(open)))
            }
            _ => Vec::new(),
        };
        unless_said(all, &need.to_string())
    }
}

impl LeftOver {
    /// The same as [`Hold::unsaid`] for what a work leaves behind.
    pub fn unsaid(&self) -> Vec<String> {
        unsaid(self.texts().collect(), &self.to_string())
    }

    /// The same as [`Hold::details`] for what a work leaves behind.
    pub fn details(&self) -> Vec<String> {
        unless_said(details(self, &[]), &self.to_string())
    }

    fn texts(&self) -> impl Iterator<Item = String> {
        wishes(&self.orders).chain(wishes(&self.done))
    }
}

fn unsaid(mut texts: Vec<String>, said: &str) -> Vec<String> {
    let is_said = |text: &String| said.contains(&format!("\"{}\"", without_quotes(text)));
    texts.retain(|text| !text.trim().is_empty() && !is_said(text));
    texts
}

fn unless_said(all: Vec<String>, said: &str) -> Vec<String> {
    if all.iter().all(|one| said.contains(one.as_str())) {
        return Vec::new();
    }
    all
}

fn texts(need: &Need) -> Vec<String> {
    match need {
        Need::StepFailed { why: text, .. }
        | Need::Login(text)
        | Need::ReviewerLogin(text)
        | Need::GaveUp(text)
        | Need::NotChecked(text)
        | Need::CheckNeedsYou(text) => vec![text.clone()],
        Need::NotReady(answer) => about_story(answer),
        Need::NotReadable(parts) => vec![parts.join(", ")],
        Need::RoundsUsed(open)
        | Need::NoProgress { open, .. }
        | Need::NotCleanWithTeam(open)
        | Need::Disputed(open) => wishes(open).collect(),
        Need::NotFinished { left, points } => left.texts().chain(wishes(points)).collect(),
        Need::Stalled(_)
        | Need::StepLimit { .. }
        | Need::UsageLimit
        | Need::StepUnclear(_)
        | Need::TestsRed
        | Need::NoChange
        | Need::WorkLimit(_)
        | Need::RerunsUsed { .. }
        | Need::MergesUsed
        | Need::ReviewsUsed
        | Need::ForeignCommit
        | Need::PrClosed(_)
        | Need::ConflictUnclear
        | Need::Unproven(_)
        | Need::WaitedTooLong(_) => Vec::new(),
    }
}

/// Why the story isn't ready, and then the questions.
fn about_story(answer: &ReadyAnswer) -> Vec<String> {
    let why = match &answer.readiness {
        Readiness::Unclear(why) | Readiness::TooBig(why) => Some(why),
        Readiness::Unknown | Readiness::Ready => None,
    };
    why.into_iter().chain(&answer.questions).cloned().collect()
}

/// What the user wants of these points, in their words.
fn wishes(points: &[Open]) -> impl Iterator<Item = String> {
    points.iter().filter_map(|point| match point {
        Open::Wish { text, .. } => Some(text.clone()),
        _ => None,
    })
}

fn details(left: &LeftOver, points: &[Open]) -> Vec<String> {
    let mut all = named(left.orders.iter().chain(points).chain(&left.done));
    let commit = left.commit.as_ref();
    all.extend(commit.map(|commit| format!("the commit \"{}\"", without_quotes(&commit.0))));
    all.extend((left.change == Change::Yes).then(|| "uncommitted changes".into()));
    all
}

/// The checks by their names. Of the others only an ID is known here, so they are counted.
fn named<'a>(points: impl Iterator<Item = &'a Open>) -> Vec<String> {
    let points: Vec<&Open> = points.collect();
    let checks = points.iter().filter_map(|point| match point {
        Open::Check { name, .. } => Some(format!("the check \"{}\"", without_quotes(name))),
        _ => None,
    });
    let count = |is_it: fn(&Open) -> bool, one: &str, more: &str| match points
        .iter()
        .filter(|point| is_it(point))
        .count()
    {
        0 => None,
        1 => Some(one.to_owned()),
        number => Some(more.replace("{}", &number.to_string())),
    };
    let others = [
        count(
            |open| matches!(open, Open::Undo { .. }),
            "undoing a weakened check",
            "undoing {} weakened checks",
        ),
        count(
            |open| matches!(open, Open::Weakened(_)),
            "a weakened check",
            "{} weakened checks",
        ),
        count(
            |open| matches!(open, Open::Remark(_)),
            "a comment of an AI",
            "{} comments of AIs",
        ),
        count(
            |open| matches!(open, Open::Finding(_)),
            "a finding of our review",
            "{} findings of our review",
        ),
        count(
            |open| matches!(open, Open::Conflict(_)),
            "a conflict",
            "{} conflicts",
        ),
    ];
    checks.chain(others.into_iter().flatten()).collect()
}
