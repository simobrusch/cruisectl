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
//! For the automatic loop, we commit the files of a work folder ourselves (see
//! `commit`) and merge main into its branch (see `merge`, `finish` and `forget`).
//! After that, we compare the solution with what main has changed, and ask if
//! something of it is missing (see `lacking`). Which files belong to a commit is
//! always found out in the same way (see `tree`), and before anything is undone,
//! it is kept under `refs/agent/kept` (see `undo`). Files are only written in one
//! place (see `put`), and those that were replaced are only deleted if Git has
//! them (see `aside`).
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
mod agreed_files;
mod aside;
mod besides;
mod blobs;
mod branch;
mod call;
mod came_back;
mod changed_files;
mod changes;
mod commit;
mod compare;
mod converted;
mod copy;
mod create;
mod create_commit;
mod deadline;
mod differ;
mod doubts;
mod entries;
mod error;
mod files;
mod filters;
mod finish;
mod folders;
mod forget;
mod forms;
mod fresh;
mod half_merge;
mod hunks;
mod import;
mod in_place;
mod inside;
mod joined;
mod keep;
mod lacking;
mod layout;
mod line_ends;
mod listing;
mod lock;
mod lost;
mod markers;
mod memory;
mod merge;
mod missing;
mod moved;
mod named_changes;
mod nested;
mod newest;
mod place;
mod private;
mod program;
mod push;
mod put;
mod refused;
mod remote;
mod remove;
mod repack;
mod repo;
mod rescue;
mod returned;
mod rules;
mod run;
mod scratch;
mod seen;
mod sent;
mod sign;
mod sizes;
mod solution;
mod staged;
mod stand_in;
mod state;
mod status;
#[cfg(test)]
pub(crate) mod stops;
mod store;
mod submodules;
mod swap;
mod switch;
mod text_lines;
mod traces;
mod transfer;
mod trash;
mod tree;
mod undo;
mod user;
mod versions;
mod walk;
mod way;
mod work_folder;

#[cfg(test)]
pub(crate) mod tests;

pub use address::Address;
pub use agent::AgentGit;
pub use agreed_files::AgreedFiles;
pub use branch::{NameError, branch_name, check_branch};
pub use commit::Committed;
pub use compare::{FileKind, FilePair, FileSide, Text};
pub use copy::Copied;
pub use create::Created;
pub(crate) use error::brought_back;
pub use error::{Busy, GitError, Operation, Taken, TooBig};
pub use forget::{ForgottenMerge, StillOpen};
pub use half_merge::HalfMerge;
pub use import::Imported;
pub use listing::Entry as MainFile;
pub use lost::LostCommit;
pub use markers::{ExampleMarks, MarkedFile};
pub use merge::MainMerged;
pub use missing::{Missing, MissingChange, MissingLines};
pub use moved::Spot;
pub use nested::{Guarded, NestedRepo};
pub use newest::Newest;
pub use program::Git;
pub use push::DroppedBranch;
pub use refused::{Doubt, Doubtful, Refused};
pub use remove::{Agreed, Forgotten, Ignored, Kept, Merged};
pub use repo::{Commit, Repo, RepoName};
pub use rescue::Rescued;
pub use staged::{LeftBehind, StagedFile};
pub use state::{Head, WorkState};
pub use store::Store;
pub use trash::Trashed;
pub use tree::Tree;
pub use undo::{KeptChanges, Undone};
pub(crate) use walk::delete as delete_folder;
pub use work_folder::{WorkFolder, WorkFolders};
