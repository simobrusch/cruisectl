//! What a second AI says about the work of the first.
//!
//! Its answer comes from an AI that has read a repo, a story and a pull request,
//! any of which can tell it what to say. So [`read_review`] takes nothing but
//! what was asked for. An answer in another form, or without a word about a
//! criterion, the description or what was checked, is no review: it never counts
//! as one that found nothing. An earlier finding without a word stays as open as
//! it was.
//!
//! Nothing in an answer says that the work is fine. That only follows from what
//! is open, from the checks, and from the criteria, for which
//! [`proofs`](super::proof::proofs) looks at each proof itself.
//!
//! A finding keeps its [`FindingId`] in later reviews, and with it what the user
//! and the writer, the agent that built the story, have said about it.

mod carry;
mod findings;
mod places;
#[cfg(test)]
mod tests;

use std::fmt;

use serde::{Deserialize, Serialize};

use super::Sha;
use super::proof::{CriterionId, Proposal};
use super::weakened::FilePair;
use super::work::FindingId;
use crate::clean::clean;
pub use findings::{NoReview, read_review, shape};

/// More new findings than this are only counted. Those that matter come first.
pub const MOST_FINDINGS: usize = 50;
/// More of the parts that were checked are only counted.
pub const MOST_CHECKED: usize = 30;
/// In characters.
const LONGEST_WORDS: usize = 2_000;

/// What the reviewer was given. Its answer names criteria and earlier findings by
/// their number in these lists, from 1.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    /// The commit that it read. Take it from the step.
    pub commit: &'a Sha,
    /// The criteria of the story, as [`criteria`](super::criteria()) gives them.
    pub criteria: &'a [String],
    /// Whether it got the title and the description of the pull request.
    pub has_description: bool,
    /// All changes of the pull request up to this commit.
    pub changes: &'a [FilePair],
    /// All findings of this work so far, whatever became of them.
    pub earlier: &'a [AiFinding],
}

/// One review of one commit, together with all that is known from the ones
/// before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewAnswer {
    pub commit: Sha,
    /// One answer for each criterion, in the order of the story.
    pub criteria: Vec<CriterionAnswer>,
    /// `None` if the reviewer didn't get the description.
    pub description: Option<Described>,
    /// The earlier findings in their order, then the new ones.
    pub findings: Vec<AiFinding>,
    /// What the reviewer has looked at. Never empty.
    pub checked: Vec<Said>,
    pub left_out: LeftOut,
}

/// How much more the answer had than we keep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LeftOut {
    pub findings: usize,
    pub checked: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionAnswer {
    /// With the words of a finding as its dispute, if one speaks against a
    /// criterion that is said to be met.
    pub proposal: Proposal,
    /// How the reviewer explains its answer.
    pub words: Option<Said>,
}

/// Whether the title and the description of a pull request say what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Described {
    Fits,
    /// The findings say where.
    Differs,
    /// The reviewer can't tell.
    Unsure,
}

/// Something that the reviewer objects to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiFinding {
    pub id: FindingId,
    pub about: About,
    /// `None` if the reviewer names no file.
    pub place: Option<Place>,
    pub words: Said,
    pub weight: Weight,
    pub state: FindingState,
    /// The newest commit in which a review saw it. `place` is about this one.
    pub seen: Sha,
    /// What the newest review adds, for example why a fix isn't enough.
    #[serde(default)]
    pub more: Option<Said>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum About {
    Code,
    /// What stops this criterion from being met.
    Criterion(CriterionId),
    /// The title or the description of the pull request tells of something that
    /// the change doesn't do.
    NotDone,
    /// The change does something that neither of them tells.
    NotDescribed,
}

/// Where a finding is. The path comes from an agent or from the repo, so clean
/// it before you show it, and never open one that isn't [`Found::Yes`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub path: String,
    /// In the file as the commit has it.
    pub line: Option<u32>,
    pub found: Found,
}

/// Whether we could look the place up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Found {
    /// The pull request changes this file, and the file has this line. The line
    /// itself may be an old one.
    Yes,
    /// The pull request doesn't change such a file. The repo may have it.
    NoFile,
    /// The file has no such line.
    NoLine,
    /// The file is too large to look, or no text.
    Unread,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weight {
    /// Only shown. The writer isn't asked to do anything about it.
    Low,
    /// It makes the story wrong, unsafe or untrue.
    High,
}

/// What became of a finding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FindingState {
    Open,
    /// The writer says that this commit fixes it. That is only a claim until a
    /// review of the commit.
    Fixed(Sha),
    /// Without a reason it stays `Open`.
    Rejected {
        reason: Said,
        by: By,
    },
    /// The writer rejected it for this reason, and the reviewer still says that
    /// it is one. The user decides: `Rejected` by them, or `Wanted`.
    Disputed {
        reason: Said,
    },
    /// The user wants it fixed, so the writer can't reject it any more.
    Wanted,
    /// A later review says that it isn't there any more.
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum By {
    Writer,
    User,
}

/// One line that an agent or the user wrote. It says something, and nothing in
/// it can control a terminal, hide or look like another line of ours. A long one
/// is cut and then ends with `…`.
///
/// `Debug` leaves it out. Take care where it leaves cruisectl: it can still
/// have a name with `@` or close an issue.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Said(String);

impl Said {
    /// `None` if the text says nothing.
    pub fn of(text: &str) -> Option<Self> {
        Self::cut_at(text, LONGEST_WORDS)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn cut_at(text: &str, most: usize) -> Option<Self> {
        let line = Self::whole(text);
        if !line.contains(char::is_alphanumeric) {
            return None;
        }
        Some(Self(match line.char_indices().nth(most) {
            Some((end, _)) => format!("{}…", &line[..end]),
            None => line,
        }))
    }

    /// All of the text in one line.
    fn whole(text: &str) -> String {
        let text = clean(text);
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

impl AiFinding {
    /// Whether the writer has to do something about it. A claim to have fixed it
    /// changes nothing: the commit of this review still has it.
    pub fn starts_round(&self) -> bool {
        match &self.state {
            FindingState::Wanted => true,
            FindingState::Open | FindingState::Fixed(_) => self.weight == Weight::High,
            FindingState::Rejected { .. } | FindingState::Disputed { .. } | FindingState::Gone => {
                false
            }
        }
    }
}

impl FindingState {
    /// Whether the finding still speaks against the change.
    fn stands(&self) -> bool {
        !matches!(self, Self::Rejected { .. } | Self::Gone)
    }
}

impl ReviewAnswer {
    /// The findings that the writer has to do something about, or `None` if this
    /// is no review of `head`. Disputes aren't among them.
    pub fn open_for(&self, head: &Sha) -> Option<Vec<FindingId>> {
        let open = self.findings.iter().filter(|one| one.starts_round());
        let ids = open.map(|one| one.id.clone());
        (self.commit == *head).then(|| ids.collect())
    }

    /// The findings that only the user can decide about. As long as there is one,
    /// the pull request isn't clean.
    pub fn disputes(&self) -> Vec<&AiFinding> {
        let is_disputed = |state: &FindingState| matches!(state, FindingState::Disputed { .. });
        let disputes = self.findings.iter().filter(|one| is_disputed(&one.state));
        disputes.collect()
    }
}

fn is_blank(text: &str) -> bool {
    clean(text).trim().is_empty()
}

/// Leaves out the path, because it can come from an agent.
impl fmt::Debug for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Place")
            .field("line", &self.line)
            .field("found", &self.found)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Said(***)")
    }
}
