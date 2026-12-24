//! Whether the proof for each criterion of a story holds.
//!
//! A reviewer proposes a test, a changed line or a check. It can be wrong or
//! make one up, so [`verify`] only believes what the commit, the runs and GitHub
//! show. Where two tests could be meant, or something could not be read, there
//! is no proof: a missing one costs a look, a false one costs trust.
//!
//! That a proof holds says that its target exists and passed. Whether it really
//! shows the criterion, only a person can tell.

mod verify;

#[cfg(test)]
mod tests;

use std::fmt;

use icu_normalizer::ComposingNormalizerBorrowed;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Changes, Check, Sha};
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
    /// `None` if the reviewer names nothing.
    pub target: Option<Target>,
    /// Why somebody doubts that the criterion is met, in the words of an agent.
    pub dispute: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    pub criterion: CriterionId,
    pub target: Option<Target>,
    pub state: ProofState,
    /// It belongs beside the proof, also if that holds.
    pub dispute: Option<String>,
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
    /// The review names no test, line or check.
    NoTarget,
    /// The commit has no such test or check, or the pull request doesn't change
    /// this line.
    NotThere,
    Skipped,
    Failed,
    /// It exists, but nothing shows that it passed on this commit.
    NotSeen,
    /// Several tests have this name, and nobody can tell which one is meant or
    /// which one passed.
    SeveralTests,
    /// What it takes to know could not be read.
    NotRead,
}

/// All that proposals are compared with. Whatever is unknown must be `None` or
/// named as unread. If it is only missing, a real proof looks made up.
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
    /// All changes of the pull request, and not only those of the last push.
    pub changes: Option<Changes>,
    /// The checks of `head`; older attempts may be among them. `None` if some
    /// could not be read.
    pub checks: Option<Vec<Check>>,
}

/// The tests of a commit that have the name of a proposed one. They count in
/// whatever file they are, because many runs name no files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeadTests {
    pub found: Vec<HeadTest>,
    /// The files that may have such a test and could not be read, for example
    /// because they are too large or in an unknown language.
    pub unread: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadTest {
    pub path: String,
    /// Its own name, without modules, classes or groups around it.
    pub name: String,
    pub line: u32,
    /// Whether it, or a group around it, never runs unless somebody asks for it.
    /// A skip under a condition is none: the runs show how that went.
    pub is_skipped: bool,
}

/// One run of tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestRun {
    /// The commit that has exactly the files of the run. For CI it is the one
    /// that GitHub names, although it may have tested a merge of it.
    pub commit: Sha,
    pub by: RunBy,
    /// Empty if the run names no tests, however green it is.
    pub results: Vec<TestResult>,
}

/// What a run says about a test. One with several cases has a result for each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestResult {
    /// The file, if the run leaves no doubt about it.
    pub path: Option<String>,
    /// As in [`HeadTest`], without the case. Don't cut it out of a longer name
    /// by guessing: `refuses and pays` is not the test `pays`.
    pub name: String,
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
/// Of several proposals for one, the first that holds counts, or else the first.
/// If a review of this commit has said something, older ones don't count.
pub fn proofs(proposals: &[Proposal], facts: &ProofFacts) -> Vec<Proof> {
    let states: Vec<_> = proposals.iter().map(|it| (it, verify(it, facts))).collect();
    let criteria = facts.criteria.iter();
    criteria
        .map(|criterion| proof(criterion, &states))
        .collect()
}

fn proof(criterion: &CriterionId, states: &[(&Proposal, ProofState)]) -> Proof {
    let about = states.iter().filter(|(it, _)| it.criterion == *criterion);
    let (old, new): (Vec<_>, Vec<_>) = about.partition(|(_, state)| *state == ProofState::Old);
    let counted = if new.is_empty() { old } else { new };
    let holds = |state: &ProofState| matches!(state, ProofState::Holds { .. });
    let first_that_holds = counted.iter().find(|(_, state)| holds(state));
    let (target, state) = match first_that_holds.or(counted.first()) {
        Some((proposal, state)) => (proposal.target.clone(), state.clone()),
        None => (None, ProofState::Missing(Why::NotReviewed)),
    };
    Proof {
        criterion: criterion.clone(),
        target,
        state,
        // A doubt stays, even if another proposal holds.
        dispute: counted.iter().find_map(|(it, _)| it.dispute.clone()),
    }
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
            .field("target", &self.target)
            .field("is_disputed", &self.dispute.is_some())
            .finish()
    }
}

/// Leaves out the dispute, because it comes from an agent.
impl fmt::Debug for Proof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proof")
            .field("criterion", &self.criterion)
            .field("target", &self.target)
            .field("state", &self.state)
            .field("is_disputed", &self.dispute.is_some())
            .finish()
    }
}
