//! A branch and a work folder per story, with the Git that is installed.
//!
//! There are four places:
//! - The user's own repo is only read, to link it and to copy what is at the
//!   remote already.
//! - The store has what is at the remote. Only we write to it.
//! - A work folder is a clone for one story that borrows the objects of the
//!   store. Its files come from an agent, but its Git folder is that of the
//!   user, and no agent ever sees it.
//! - An agent gets a Git folder of its own, which its sandbox shows in place of
//!   the other one. Nothing in it is trusted. Git looks at it in a sandbox (see
//!   `inside`), and its commits come over as bytes (see `transfer`).
//!
//! In both, Git gets settings of ours in place of those that are there (see
//! `stand_in`).
//!
//! What stays: whoever runs a program from a work folder, such as its tests,
//! runs what the agent wrote. If someone uses Git inside a repo that an agent
//! has made below, Git obeys the settings of that repo. In the work folder
//! itself, Git is kept out of such repos (see `nested`) and out of submodules
//! (see `submodules`), as they are when `guard` or another action of ours
//! begins. This leaves:
//! - a repo that an agent makes after that, until the next `guard`,
//! - one that a `.gitignore` of the agent brings back, or that is in the place of
//!   a file that Git knows: both are named,
//! - one where the user's next `git pull` puts a new submodule,
//! - submodules after `git sparse-checkout`, until the next action. Those that
//!   the agent's sandbox covered are empty,
//! - a repo in the place of a submodule that wasn't covered: a new one, or one
//!   whose folder was deleted and made anew while the agent ran, which takes
//!   only a checkout of an older commit and back. Even `git status` obeys it
//!   until the next `guard`, which names it as open. After that, only
//!   `git submodule` goes in. So nobody may switch branches in a work folder
//!   while its agent runs.

mod address;
mod agent;
mod branch;
mod call;
mod came_back;
mod changes;
mod create;
mod deadline;
mod entries;
mod error;
mod files;
mod filters;
mod folders;
mod import;
mod inside;
mod layout;
mod lock;
mod lost;
mod memory;
mod nested;
mod program;
mod push;
mod remote;
mod remove;
mod repack;
mod repo;
mod rescue;
mod run;
mod scratch;
mod sent;
mod sizes;
mod staged;
mod stand_in;
mod state;
mod status;
mod store;
mod submodules;
mod switch;
mod transfer;
mod trash;
mod user;
mod walk;
mod work_folder;

#[cfg(test)]
mod tests;

pub use address::Address;
pub use agent::AgentGit;
pub use branch::{NameError, branch_name, check_branch};
pub use create::Created;
pub use error::{Busy, GitError, Operation, Taken, TooBig};
pub use import::Imported;
pub use lost::LostCommit;
pub use nested::{Guarded, NestedRepo};
pub use program::Git;
pub use push::DroppedBranch;
pub use remove::{Agreed, Forgotten, Ignored, Kept, Merged};
pub use repo::{Commit, Repo, RepoName};
pub use rescue::Rescued;
pub use staged::{LeftBehind, StagedFile};
pub use state::{Head, WorkState};
pub use store::Store;
pub use trash::Trashed;
pub use work_folder::{WorkFolder, WorkFolders};
