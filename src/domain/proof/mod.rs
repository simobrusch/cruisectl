//! Whether the proof for each criterion of a story holds.
//!
//! A reviewer proposes a test, a changed line or a check. It can be wrong or
//! make one up, so [`verify`] only believes what the commit, the runs and GitHub
//! show. Where two tests could be meant, or something could not be read, there
//! is no proof: a missing one costs a look, a false one costs trust.
//!
//! That a proof holds says that its target exists and passed. Whether it really
//! shows the criterion, only a person can tell.

mod head;
mod verify;

#[cfg(test)]
mod head_tests;
#[cfg(test)]
mod tests;

use std::fmt;

use icu_normalizer::ComposingNormalizerBorrowed;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Changes, Check, Sha};
use crate::clean::clean;
pub use head::WantedFiles;
pub use verify::verify;

/// Changes with how the ID is made. All saved proofs become old then.
const FORM: &str = "criterion 1";

/// Knows a criterion by its text. Another text is another criterion, but line
/// breaks and spaces don't count.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CriterionId(pub String);

/// What shows that a criterion is met. It comes from an agent, so clean it
/// before you show it, and look the path up instead of opening it as it is.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Test {
        path: String,
        /// As in [`HeadTest`].
        name: String,
    },
    /// A line of the file as it is after the change.
    Change {
        path: String,
        line: u32,
    },
    Check {
        name: String,
    },
}

/// What a review says about one criterion.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub criterion: CriterionId,
    /// The commit that was reviewed. Take it from the step and not from the
    /// answer of the agent.
    pub commit: Sha,
    pub answer: Answer,
    /// Where to see it, whatever the answer is. `None` if the reviewer names
    /// nothing.
    pub target: Option<Target>,
    /// Why somebody doubts the answer, in the words of an agent.
    pub dispute: Option<String>,
}

/// Whether the reviewer says that the criterion is met.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Met,
    NotMet,
    /// The reviewer can't tell.
    Unsure,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    pub criterion: CriterionId,
    pub target: Option<Target>,
    pub state: ProofState,
    /// All doubts, each once. They belong beside the proof, also if it holds.
    pub disputes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProofState {
    Holds {
        where_seen: Seen,
    },
    Missing(Why),
    /// It was for another commit, or for a criterion that has another text now.
    Old,
}

/// Where the proof was seen, and what to open for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seen {
    Test {
        /// Where it starts in its file.
        line: u32,
        by: RunBy,
    },
    /// The line is one of those that the pull request adds or changes.
    Change,
    Check(CiJob),
}

/// Who ran the tests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunBy {
    Ci(CiJob),
    /// The engine, on this computer.
    Us,
}

/// Leads to the log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiJob {
    pub check: String,
    pub job: Option<u64>,
    pub url: Option<String>,
}

/// Why there is no proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// No review has said anything about this criterion, for example because it
    /// is new.
    NotReviewed,
    /// The review says that the criterion isn't met.
    NotMet,
    /// The review can't tell whether it is met.
    Unsure,
    /// The review names no test, line or check.
    NoTarget,
    /// The commit has no such test or check, or the pull request doesn't change
    /// this line or left it empty.
    NotThere,
    Skipped,
    Failed,
    /// It exists, but nothing shows that it passed on this commit.
    NotSeen,
    /// The name can be that of several tests, and nobody can tell which one is
    /// meant, or which one passed or failed.
    SeveralTests,
    /// What it takes to know could not be read, or not to its end.
    NotRead,
}

/// All that proposals are compared with. Whatever is unknown must be `None` or
/// named as unread. If it is only missing, a real proof looks made up. What is
/// of another commit than `head` counts as unread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofFacts {
    /// The newest commit of the pull request.
    pub head: Sha,
    /// The criteria that the story has now, in its order.
    pub criteria: Vec<CriterionId>,
    pub tests: Option<HeadTests>,
    /// Also runs of older commits; they don't count. Of each job only the newest
    /// attempt.
    pub runs: Vec<TestRun>,
    /// Whether `runs` has all runs of `head`, also those that nobody could read.
    pub has_all_runs: bool,
    /// All changes of the pull request, and not only those of the last push.
    pub changes: Option<Changes>,
    /// `None` if some could not be read.
    pub checks: Option<HeadChecks>,
}

/// The checks of a commit; older attempts may be among them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadChecks {
    pub commit: Sha,
    pub all: Vec<Check>,
}

/// The tests of a commit that have the name of a proposed one. They count in
/// whatever file they are, because many runs name no files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadTests {
    pub commit: Sha,
    pub found: Vec<HeadTest>,
    pub unread: Vec<Unread>,
}

/// A file that may have a test with this name, and nobody can tell: it is too
/// large or in an unknown language, it makes names while it runs, or its code has a
/// form that no known runner surely runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread {
    /// As in [`HeadTest`].
    pub path: String,
    pub name: String,
    /// Why nobody can tell, in plain words.
    pub why: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadTest {
    /// From the root of the repository, with `/` between the folders.
    pub path: String,
    /// Its own name, without modules, classes or groups around it. A part of a Go
    /// test has the name of the proposal: with spaces, or with the `_` that a run
    /// writes for them.
    pub name: String,
    pub line: u32,
    /// Whether it, or a group around it, never runs unless somebody asks for it, or
    /// passes whatever it finds, such as `it.fails`. A skip under a condition is none:
    /// the runs show how that went.
    pub is_skipped: bool,
}

/// One run of tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestRun {
    /// The commit that has exactly the files of the run. For CI it is the one
    /// that GitHub names, although it may have tested a merge of it.
    pub commit: Sha,
    pub by: RunBy,
    /// Whether it ran to its end and all that it says was read. Otherwise its
    /// failures count, but no test counts as passed.
    pub is_whole: bool,
    /// Empty if the run names no tests, however green it is.
    pub results: Vec<TestResult>,
}

/// What a run says about a test. One with several cases has a result for each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestResult {
    /// The file as in [`HeadTest`], if the run leaves no doubt about it.
    pub path: Option<String>,
    /// As in [`HeadTest`], without the case. Don't cut it out of a longer name
    /// by guessing: `refuses and pays` is not the test `pays`.
    pub name: String,
    /// Which case it is, such as `amex` in `takes_card[amex]`. Each one that a
    /// run names has to pass somewhere.
    pub case: Option<String>,
    pub end: TestEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestEnd {
    Passed,
    Skipped,
    /// Also if it was stopped, or ended in a way that we don't know.
    Failed,
}

impl CriterionId {
    pub fn of(text: &str) -> Self {
        let text = ComposingNormalizerBorrowed::new_nfc().normalize(text);
        let words: Vec<_> = text.split_whitespace().collect();
        let bytes = Sha256::digest(format!("{FORM}\n{}", words.join(" ")));
        Self(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

/// One proof for each criterion that the story has now, in its order.
///
/// The proposals have to come in the order of the reviews, the oldest first. For
/// each criterion only those about `head` count, or without any those about the
/// commit that was reviewed last. Leave out what a later review of the same
/// commit replaces.
///
/// Of several that count, one that says "not met" is shown, or else the first
/// that holds, or else the first.
pub fn proofs(proposals: &[Proposal], facts: &ProofFacts) -> Vec<Proof> {
    let criteria = facts.criteria.iter();
    let proof = |criterion| proof(criterion, proposals, facts);
    criteria.map(proof).collect()
}

fn proof(criterion: &CriterionId, proposals: &[Proposal], facts: &ProofFacts) -> Proof {
    let about = || proposals.iter().filter(|it| it.criterion == *criterion);
    let is_new = about().any(|it| it.commit == facts.head);
    let last = about().next_back().map(|it| &it.commit);
    let commit = if is_new { Some(&facts.head) } else { last };
    let counted: Vec<_> = about()
        .filter(|it| Some(&it.commit) == commit)
        .map(|it| (it, verify(it, facts)))
        .collect();
    // The smallest is shown.
    let rank = |state: &ProofState| match state {
        ProofState::Missing(Why::NotMet) => 0,
        ProofState::Holds { .. } => 1,
        _ => 2,
    };
    let shown = counted.iter().min_by_key(|(_, state)| rank(state));
    let (target, state) = match shown {
        Some((proposal, state)) => (proposal.target.clone(), state.clone()),
        None => (None, ProofState::Missing(Why::NotReviewed)),
    };
    let mut disputes: Vec<String> = Vec::new();
    for dispute in counted.iter().filter_map(|(it, _)| it.dispute.as_ref()) {
        if !is_blank(dispute) && !disputes.contains(dispute) {
            disputes.push(dispute.clone());
        }
    }
    Proof {
        criterion: criterion.clone(),
        target,
        state,
        disputes,
    }
}

/// Whether nobody would see anything of the text.
fn is_blank(text: &str) -> bool {
    clean(text).trim().is_empty()
}

/// Leaves out all texts, because they come from an agent.
impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Test { .. } => "Test(***)",
            Self::Change { .. } => "Change(***)",
            Self::Check { .. } => "Check(***)",
        })
    }
}

/// Leaves out the dispute, because it comes from an agent.
impl fmt::Debug for Proposal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proposal")
            .field("criterion", &self.criterion)
            .field("commit", &self.commit)
            .field("answer", &self.answer)
            .field("target", &self.target)
            .field("is_disputed", &self.dispute.is_some())
            .finish()
    }
}

/// Leaves out the disputes, because they come from an agent.
impl fmt::Debug for Proof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proof")
            .field("criterion", &self.criterion)
            .field("target", &self.target)
            .field("state", &self.state)
            .field("is_disputed", &!self.disputes.is_empty())
            .finish()
    }
}
