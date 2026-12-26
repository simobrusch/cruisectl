//! What the user's own answers change about "clean".
//!
//! They are on this computer only, so whoever reads GitHub doesn't know them.

use jiff::Timestamp;

use super::{Answered, Cleanliness, Flaw, Gap, RemarkId, RemarkKind, Standing};
use super::{has_read_all, in_order, judged, standing_after};
use crate::domain::{Pr, Remark, RemarkHead, Sha, Talk, Thread};

/// What the user said here about a remark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnAnswer {
    pub answer: Answered,
    pub at: Timestamp,
    /// When the text that they saw was changed the last time, `None` if it never was.
    /// Some bots write each of their reviews over the one before, so an answer is
    /// about one text only.
    pub edited: Option<Timestamp>,
}

impl OwnAnswer {
    pub(super) fn about(&self, edited: Option<Timestamp>) -> Option<&Answered> {
        (self.edited == edited).then_some(&self.answer)
    }
}

/// Whether this answer leaves nothing to do about such a remark of an AI.
pub fn settles(kind: RemarkKind, answer: &Answered) -> bool {
    standing_after(kind, answer) == Standing::Settled
}

impl Cleanliness {
    pub fn flaws(&self) -> &[Flaw] {
        match self {
            Self::NotClean { flaws, .. } => flaws,
            Self::Clean(_) | Self::Unknown(_) => &[],
        }
    }

    pub fn gaps(&self) -> &[Gap] {
        match self {
            Self::Clean(_) => &[],
            Self::NotClean { gaps, .. } | Self::Unknown(gaps) => gaps,
        }
    }

    /// Whether there may be checks that nobody has seen.
    pub fn hides_checks(&self) -> bool {
        !has_read_all(self.gaps())
    }

    /// The same with one more thing that nobody knows.
    #[must_use]
    pub fn with_gap(self, gap: Gap) -> Self {
        let with = |gaps: Vec<Gap>| in_order(gaps.into_iter().chain([gap]));
        match self {
            Self::Clean(_) => Self::Unknown(with(Vec::new())),
            Self::Unknown(gaps) => Self::Unknown(with(gaps)),
            Self::NotClean { flaws, gaps } => Self::NotClean {
                flaws,
                gaps: with(gaps),
            },
        }
    }

    /// The same after what the user said about these remarks. Only those of an AI
    /// can be settled like this. Call it on what was read from GitHub, not on an
    /// earlier result: an answer can change.
    #[must_use]
    pub fn with_answers<'a>(
        &self,
        head: &Sha,
        remarks: &[RemarkHead],
        answer_to: impl Fn(&RemarkId) -> Option<&'a OwnAnswer>,
    ) -> Self {
        let standing = |id: &RemarkId| {
            let mut of_ai = remarks.iter().filter(|remark| remark.from_ai);
            let remark = of_ai.find(|remark| remark.id == *id)?;
            let answer = answer_to(id)?.about(remark.edited)?;
            let answer = valid(answer, head)?;
            Some(standing_after(remark.kind, &answer))
        };
        let (flaws, gaps) = match self {
            Self::Clean(_) => return self.clone(),
            Self::NotClean { flaws, gaps } => (flaws.as_slice(), gaps),
            Self::Unknown(gaps) => (&[][..], gaps),
        };
        let unconfirmed = flaws.iter().filter_map(|flaw| match flaw {
            Flaw::OpenAiRemark(id) if standing(id) == Some(Standing::Unconfirmed) => {
                Some(Gap::FixUnconfirmed(id.clone()))
            }
            _ => None,
        });
        let is_open = |flaw: &&Flaw| match flaw {
            Flaw::OpenAiRemark(id) => standing(id).is_none_or(|now| now == Standing::Open),
            _ => true,
        };
        let is_unknown = |gap: &&Gap| match gap {
            Gap::FixUnconfirmed(id) => standing(id) != Some(Standing::Settled),
            _ => true,
        };
        let gaps = gaps.iter().filter(is_unknown).cloned().chain(unconfirmed);
        let flaws = flaws.iter().filter(is_open).cloned().collect();
        judged(flaws, in_order(gaps), head)
    }
}

/// The answer as far as the user can know it. Only GitHub knows of a resolved
/// thread, and the newest commit is in the branch for sure.
fn valid(answer: &Answered, head: &Sha) -> Option<Answered> {
    match answer {
        Answered::Resolved => None,
        Answered::Fixed { commit, .. } if commit == head => Some(Answered::Fixed {
            commit: commit.clone(),
            in_branch: Some(true),
        }),
        _ => Some(answer.clone()),
    }
}

impl Pr {
    /// See [`Cleanliness::with_answers`]. A remark of a colleague waits no more once
    /// the user has marked it as seen, which says nothing about "clean".
    #[must_use]
    pub fn with_answers<'a>(self, answer_to: impl Fn(&RemarkId) -> Option<&'a OwnAnswer>) -> Self {
        let Some(remarks) = &self.remarks else {
            return self;
        };
        let clean = self.clean.with_answers(&self.head, remarks, &answer_to);
        let is_settled = |remark: &RemarkHead| {
            let answer = answer_to(&remark.id).and_then(|own| own.about(remark.edited));
            if !remark.from_ai {
                return answer == Some(&Answered::Seen);
            }
            let answer = answer.and_then(|answer| valid(answer, &self.head));
            answer.is_some_and(|answer| settles(remark.kind, &answer))
        };
        let remarks = remarks.iter().map(|remark| RemarkHead {
            open: remark.open && !is_settled(remark),
            ..remark.clone()
        });
        Self {
            remarks: Some(remarks.collect()),
            clean,
            ..self
        }
    }
}

impl Talk {
    /// The same with what the user said here about the remarks.
    #[must_use]
    pub fn with_answers<'a>(
        self,
        head: &Sha,
        answer_to: impl Fn(&RemarkId) -> Option<&'a OwnAnswer>,
    ) -> Self {
        let answered = |remark: Remark| {
            let own = answer_to(&remark.id).and_then(|own| own.about(remark.edited));
            let own = own.filter(|_| !remark.is_settled());
            let own = own.filter(|own| remark.from_ai || **own == Answered::Seen);
            let own = own.and_then(|answer| valid(answer, head));
            let answered = Remark {
                answer: own.or_else(|| remark.answer.clone()),
                ..remark
            };
            Remark {
                open: answered.open && !answered.is_settled(),
                ..answered
            }
        };
        let threads = self.threads.into_iter().map(|thread| Thread {
            remarks: thread.remarks.into_iter().map(answered).collect(),
            ..thread
        });
        Self {
            threads: threads.collect(),
            ..self
        }
    }
}
