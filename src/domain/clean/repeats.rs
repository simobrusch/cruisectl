//! What an AI says again although the user has rejected it.
//!
//! Copilot reads all of a pull request anew each time, and forgets what became of its
//! earlier remarks.

use serde::{Deserialize, Serialize};

use super::{Answered, OwnAnswer, is_blank};
use crate::domain::{Remark, RemarkId, SeenRemark, Talk, Thread, ThreadKind};

/// A remark that says what its author has said before about the same line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repeat {
    pub remark: SeenRemark,
    /// The earlier ones, the newest first. Never empty.
    pub of: Vec<SeenRemark>,
}

impl Repeat {
    /// What the user said to the earlier remarks, if that settles this one too. Only a
    /// rejection does: something that comes again was not fixed. An answer to the
    /// remark itself always counts more.
    pub fn answer<'a>(
        &self,
        answer_to: impl Fn(&RemarkId) -> Option<&'a OwnAnswer>,
    ) -> Option<OwnAnswer> {
        if answer_to(&self.remark.id).is_some() {
            return None;
        }
        let mut earlier = self.of.iter();
        let (old, own) = earlier.find_map(|old| Some((old, answer_to(&old.id)?)))?;
        let answer = own.about(old.edited)?;
        let is_reason = matches!(answer, Answered::Rejected(why) if !is_blank(&why));
        is_reason.then(|| OwnAnswer {
            answer: answer.clone(),
            at: own.at,
            edited: self.remark.edited,
        })
    }
}

impl Talk {
    /// Which remarks of an AI repeat others. Only one that is surely the same counts, or a
    /// new problem would be taken for a rejected one: the same words of the same author
    /// at the line that GitHub still knows as the same.
    pub fn repeats(&self) -> Vec<Repeat> {
        let firsts: Vec<_> = self.threads.iter().filter_map(first_of_ai).collect();
        let repeat = |(thread, remark): &(&Thread, &Remark)| {
            let is_earlier = |(at, old): &&(&Thread, &Remark)| {
                old.at < remark.at
                    && old.author.id == remark.author.id
                    && at.place == thread.place
                    && old.text.trim() == remark.text.trim()
            };
            let mut earlier: Vec<_> = firsts.iter().filter(is_earlier).collect();
            earlier.sort_by_key(|(_, old)| std::cmp::Reverse(old.at));
            let of: Vec<_> = earlier.iter().map(|(_, old)| old.as_seen()).collect();
            let remark = remark.as_seen();
            (!of.is_empty()).then_some(Repeat { remark, of })
        };
        firsts.iter().filter_map(repeat).collect()
    }
}

/// What an AI began this thread with, if both its words and its line are known for sure.
fn first_of_ai(thread: &Thread) -> Option<(&Thread, &Remark)> {
    let has_line = thread.kind == ThreadKind::Lines && thread.about.is_some();
    let remark = thread.remarks.first()?;
    let has_words = !remark.is_cut && !is_blank(&remark.text);
    let is_sure = has_line && !thread.is_outdated && has_words && remark.from_ai;
    is_sure.then_some((thread, remark))
}
