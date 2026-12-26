//! What can go wrong with Git, in words for the user.

use std::fmt;
use std::path::{Path, PathBuf};

use super::branch::NameError;
use super::push::DroppedBranch;
use super::refused::Refused;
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
        "This repo has too many files for cruisectl: Git's list of them is too \
         long. Work on it without cruisectl."
    )]
    TooManyFiles,
    /// With the branch of the story.
    #[error(
        "Looking through the new commits of {0} took more than 2 minutes, so it was \
         stopped. Nothing was changed. Try again, or with fewer commits at once."
    )]
    TookTooLong(String),
    #[error("The remote took too long. Nothing was pushed. Try again.")]
    RemoteTooSlow,
    #[error(
        "Another command has been loading from the remote of this repo for a long \
         time. Try again when it is done."
    )]
    StoreBusy,
    /// Also with the branch.
    #[error(
        "Sending the commits of {0} took more than 10 minutes, so it was stopped. \
         The remote may have them already. Push again to find out."
    )]
    PushCut(String),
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
        "The last agent here has work that is not on the branch. Take it over first, \
         or put it aside. If you have removed commits with a rebase since, put it \
         aside: taking it over would bring them back."
    )]
    AgentWork,
    /// The start has to be enough, because a question shows no more of it. Then it names
    /// the only commands that are safe: in the Git folder of the agent, Git would start
    /// programs that the agent has written into the settings there.
    #[error(
        "The agent may have left work in a Git stash. Go on without it, or get it \
         first: in {}, run \"git fetch {} refs/stash\" and then \"git stash apply \
         FETCH_HEAD\". Run nothing in the folder that the first one names, because the agent \
         could write its settings.",
        .folder.display(),
        as_word(.old)
    )]
    Stash {
        /// The work folder.
        folder: PathBuf,
        /// The Git folder of the agent, which is out of the way now.
        old: PathBuf,
    },
    #[error("You have staged changes. Commit or unstage them first. The first one is {}.", .0[0].display())]
    Staged(Vec<PathBuf>),
    #[error(
        "The remote has removed {count} of the commits that the branch {branch} is \
         based on. A push would bring them back, so nothing was pushed. In \
         the work folder, run \"git fetch\" and then \
         \"git rebase -i --no-ff origin/{base}\", or name the branch that yours is \
         based on instead. Delete the lines of commits that are not yours."
    )]
    Removed {
        count: usize,
        branch: String,
        /// The default branch.
        base: String,
    },
    #[error("{} Push again if you want it.", brought_back(.0))]
    Deleted(Vec<DroppedBranch>),
    #[error("Git needs a file at {}, but something else is there. Remove it first.", .0.display())]
    NotAFile(PathBuf),
    #[error(transparent)]
    TooBig(#[from] TooBig),
    #[error(transparent)]
    Refused(#[from] Refused),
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

/// A path as one word of a command in a shell.
fn as_word(path: &Path) -> String {
    let path = path.display().to_string();
    let is_plain = |c: char| c.is_alphanumeric() || "/._~@:+-".contains(c);
    if path.starts_with('/') && path.chars().all(is_plain) {
        path
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

/// What [`GitError::Deleted`] is about, without what to do then.
pub(crate) fn brought_back(branches: &[DroppedBranch]) -> String {
    let count: usize = branches.iter().map(|branch| branch.commits.len()).sum();
    let names: Vec<&str> = branches.iter().map(|branch| branch.name.as_str()).collect();
    let commits = if count == 1 {
        "commit comes"
    } else {
        "commits come"
    };
    format!(
        "{count} {commits} from {}, which the remote may have deleted or set back. A push would \
         bring that back.",
        names.join(", ")
    )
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
