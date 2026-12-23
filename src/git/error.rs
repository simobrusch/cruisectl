//! What can go wrong with Git, in words for the user.

use std::fmt;
use std::path::PathBuf;

use super::branch::NameError;
use super::push::DeletedBranch;
use super::repo::Commit;
use super::work_folder::WorkFolder;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GitError {
    #[error("Git is not installed. Install version 2.34 or newer.")]
    NotInstalled,
    #[error("Git {found} is too old. Install version 2.34 or newer.")]
    TooOld { found: String },
    #[error("Git took too long and was stopped. Try again.")]
    TimedOut,
    #[error("Git's answer was too long, so it was stopped.")]
    TooMuchOutput,
    #[error(
        "Another Git command is using this repo ({0}). Try again when it is done. \
         If none is running, one was cut off: remove its lock file."
    )]
    InUse(String),
    #[error("{} is not a Git repo.", .0.display())]
    NotARepo(PathBuf),
    #[error("The address of the remote can't be used: {0}.")]
    Address(&'static str),
    #[error(
        "The address of the remote has a password or token in it. Take it out with \
         \"git remote set-url origin\", and log in with a credential helper or SSH."
    )]
    Password,
    #[error("The repo {0} is not linked yet.")]
    NotLinked(String),
    #[error("Another command is working on this story. Try again when it is done.")]
    AlreadyWorking,
    #[error("{0:?} is not a repo name like owner/name.")]
    RepoName(String),
    #[error(transparent)]
    Name(#[from] NameError),
    #[error("{0} is not a branch for a story. Nothing is pushed to it.")]
    Protected(String),
    #[error("The remote doesn't say which branch is its default, so nothing was pushed.")]
    NoDefaultBranch,
    #[error("The repo has no commit {0}.")]
    NoCommit(String),
    #[error(transparent)]
    Taken(#[from] Taken),
    #[error("The work folder {} is gone. It was moved or deleted.", .0.display())]
    Missing(PathBuf),
    #[error("{} is no longer the clone that was made for this story.", .0.display())]
    Changed(PathBuf),
    #[error(
        "{} belongs to a filter such as Git LFS. cruisectl doesn't run filters yet, \
         so push this branch yourself.",
        .0.display()
    )]
    NeedsFilter(PathBuf),
    #[error(transparent)]
    Busy(#[from] Busy),
    #[error("The branch has other commits by now. Look at them, then push again.")]
    BranchMoved,
    #[error("The branch {0} only leads to another one. Nothing was pushed.")]
    Symbolic(String),
    #[error("Something else than the branch of the story is checked out here.")]
    OtherHead,
    #[error(
        "The last agent here has work that is not on the branch yet. Take it over \
         first, or put it aside."
    )]
    AgentWork,
    #[error("You have staged changes. Commit or unstage them first. The first one is {}.", .0[0].display())]
    Staged(Vec<PathBuf>),
    #[error(
        "The remote has removed {count} of the commits that the branch {branch} is \
         based on. A push would bring them back, so nothing was pushed. Rebase the \
         branch first."
    )]
    Removed { count: usize, branch: String },
    #[error(
        "{} commits come from {}, which the remote has deleted. A push would bring \
         them back.",
        .0.iter().map(|branch| branch.commits.len()).sum::<usize>(),
        .0.iter().map(|branch| branch.name.as_str()).collect::<Vec<_>>().join(", ")
    )]
    Deleted(Vec<DeletedBranch>),
    #[error("Git needs a file at {}, but something else is there. Remove it first.", .0.display())]
    NotAFile(PathBuf),
    #[error(transparent)]
    TooBig(#[from] TooBig),
    #[error("{} is a link now, but a submodule belongs there. Remove it first.", .0.display())]
    Link(PathBuf),
    #[error("This needs bubblewrap, which is missing or doesn't work here.")]
    NoSandbox,
    #[error("The remote didn't take the branch: {0}")]
    Rejected(String),
    #[error("Git failed: {0}")]
    Failed(String),
    #[error("Could not use {}: {why}.", path.display())]
    File { path: PathBuf, why: String },
}

impl GitError {
    pub(super) fn file(path: impl Into<PathBuf>, error: &std::io::Error) -> Self {
        Self::File {
            path: path.into(),
            why: error.kind().to_string(),
        }
    }
}

/// Why commits of an agent were not taken over.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TooBig {
    #[error("The agent has committed {}, which is bigger than 100 MB.", .0.display())]
    File(PathBuf),
    /// A commit, or the list of the files in a folder.
    #[error("The agent has made a commit with an entry of more than 5 MB ({0}).")]
    Other(String),
    #[error("The commits of the agent have more than 1 GB together.")]
    Together,
    #[error("The agent has made a commit that adds or changes more than 1,000,000 files.")]
    Files,
}

/// What is in the way of a new branch or work folder. Nothing of it was
/// touched.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Taken {
    #[error("There is a work folder for this branch already: {}.", .0.path().display())]
    WorkFolder(WorkFolder),
    #[error("The branch exists at the remote already.")]
    Branch(Commit),
    #[error("{} exists already. Move it away.", .0.display())]
    Path(PathBuf),
}

/// Why a work folder has to be left alone for now.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Busy {
    #[error(
        "Another Git command is working in the work folder. If none is running, one \
         was cut off: remove the file .git/index.lock there."
    )]
    GitRunning,
    #[error("The work folder is in the middle of a {0}.")]
    Doing(Operation),
}

/// Something that Git does in several steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Rebase,
    Merge,
    CherryPick,
    Revert,
    /// Several commits to pick or revert, of which some are left.
    Series,
    Bisect,
}

impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Rebase => "rebase",
            Self::Merge => "merge",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
            Self::Series => "cherry-pick or revert of several commits",
            Self::Bisect => "bisect",
        })
    }
}
