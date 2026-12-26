//! The work folders on Git, and what the steps of a work do in them.
//!
//! The steps come one after the other, and the engine sees to it that nobody else is
//! in the folder of a work. What the user has to decide first is an error that ends in
//! a question, and by then nothing has changed.

mod beside;
mod failure;
mod inspect;
mod linked;
mod live;
mod quiet;
mod review;
mod temp;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

pub(super) use self::beside::Beside;
use self::failure::{failed, question};
use self::linked::Linked;
pub(super) use self::linked::repo_in;
pub(super) use self::live::{LiveFolders, Look, Opening};
use self::temp::Temps;
use super::ReadSettings;
use crate::agent::{AgentPlace, Runner, TestEnd, TestStop};
use crate::clean::clean;
use crate::config::{HOLDS_LOGINS, RepoConfig, holds_logins};
use crate::domain::Sha;
use crate::domain::weakened::WeakChange;
use crate::domain::work::{Merged, Tree, WorkPlace};
use crate::engine::create::on_disk;
use crate::engine::works::{Changed, Cut, Failure, Folders, Guide, Newest, Start, TestRun, Tested};
use crate::git::{
    Agreed, AgreedFiles, Commit, GitError, Head, Kept, MainMerged, Taken, WorkFolder, WorkFolders,
};

/// Where a repo says how to work in it.
const GUIDES: [&str; 2] = ["CLAUDE.md", "AGENTS.md"];

pub(super) struct GitFolders {
    linked: Linked,
    runner: Arc<Runner>,
    temps: Temps,
}

impl GitFolders {
    /// Everything is kept in `data_dir`, and the runner has to be the one for all steps.
    pub fn new(data_dir: &Path, runner: Arc<Runner>, settings: ReadSettings) -> Self {
        Self {
            linked: Linked::new(data_dir, settings),
            runner,
            temps: Temps::new(data_dir),
        }
    }

    /// With this Git in place of the one that is installed.
    #[cfg(test)]
    fn with_git(self, git: crate::git::Git) -> Self {
        Self {
            linked: self.linked.with_git(git),
            ..self
        }
    }

    async fn clean_up_at(&self, now: Timestamp) {
        self.temps.delete_old().await;
        self.linked.clean_up(now).await;
    }

    /// In a copy with a Git folder of its own, so that nothing the tests do there can be
    /// taken for the work of the agent.
    async fn test_copy(
        &self,
        work: &WorkPlace,
        [copy, git, temp]: &[PathBuf; 3],
        test: (&str, &RepoConfig),
        limit: Duration,
        stop: CancellationToken,
    ) -> Result<Cut<Tested>, Failure> {
        let (folders, folder) = self.open(work).await?;
        if !folders.store().has_sandbox() {
            return Err(failed(GitError::NoSandbox));
        }
        let (command, repo) = test;
        let tools = tools_of(repo).await?;
        let copied = folders.copy(&folder, copy, git).await.map_err(failed)?;
        let place = AgentPlace {
            network: repo.network.clone(),
            tools,
            ..AgentPlace::new(&copied.git, temp.clone())
        };
        let run = self.runner.run_test(&place, command, limit, stop).await;
        let end = run.map_err(|why| Failure {
            why: without_stop(&why),
            again: true,
        })?;
        result_of(tree_of(&copied.tree), command, end)
    }

    /// The folder of a work that has one.
    async fn open(&self, work: &WorkPlace) -> Result<(WorkFolders, WorkFolder), Failure> {
        let folders = self.linked.folders(&work.repo).await?;
        let folder = folder_of(&folders, work).await?;
        Ok((folders, folder))
    }
}

#[async_trait]
impl Folders for GitFolders {
    async fn make(&self, work: &WorkPlace) -> Result<Start, Failure> {
        let folders = self.linked.newest(&work.repo).await?;
        let main = main_of(&folders).await?;
        match folders.create(&work.branch, &main).await {
            Ok(created) => {
                let newest = folders.newest(&created.folder).await.map_err(failed)?;
                Ok(start(&newest))
            }
            Err(GitError::Taken(Taken::WorkFolder(folder))) => {
                make_room(&folders, &folder).await?;
                let created = folders.create(&work.branch, &main).await.map_err(failed)?;
                let newest = folders.newest(&created.folder).await.map_err(failed)?;
                Ok(start(&newest))
            }
            Err(error) => Err(failed(error)),
        }
    }

    async fn find(&self, work: &WorkPlace) -> Result<Option<Start>, Failure> {
        let folders = self.linked.folders(&work.repo).await?;
        match folders.find(&work.branch).await.map_err(failed)? {
            // One with changes isn't the one that was just made.
            Some(folder) => untouched(&folders, &folder).await,
            None => Ok(None),
        }
    }

    async fn path(&self, work: &WorkPlace) -> Result<Option<PathBuf>, Failure> {
        let Some(folders) = self.linked.existing(&work.repo).await? else {
            return Ok(None);
        };
        let folder = folders.find(&work.branch).await.map_err(failed)?;
        Ok(folder.map(|folder| folder.path().to_path_buf()))
    }

    async fn is_quiet(&self, work: &WorkPlace) -> Result<bool, Failure> {
        let folders = self.linked.folders(&work.repo).await?;
        let Some(folder) = folders.find(&work.branch).await.map_err(failed)? else {
            return Ok(true);
        };
        is_folder_quiet(&folder).await
    }

    async fn tree(&self, work: &WorkPlace) -> Result<Tree, Failure> {
        let (folders, folder) = self.open(work).await?;
        let tree = folders.tree(&folder).await.map_err(failed)?;
        Ok(tree_of(&tree))
    }

    async fn agent_place(&self, work: &WorkPlace) -> Result<AgentPlace, Failure> {
        let (folders, folder) = self.open(work).await?;
        let (_, repo) = self.linked.settings_of(&work.repo).await?;
        let tools = tools_of(&repo).await?;
        let git = folders.prepare_unattended(&folder).await.map_err(failed)?;
        let temp = self.temps.create().await?;
        Ok(AgentPlace {
            network: repo.network,
            tools,
            ..AgentPlace::new(&git, temp)
        })
    }

    async fn review_place(&self, work: &WorkPlace, commit: &Sha) -> Result<AgentPlace, Failure> {
        self.copy_for_review(work, commit).await
    }

    async fn changed(&self, work: &WorkPlace, commit: &Sha) -> Result<Changed, Failure> {
        self.changed_by(work, commit).await
    }

    async fn leave_place(&self, place: &AgentPlace) {
        // Only what lies among the temporary folders is deleted: a copy, but never the
        // work folder.
        for folder in [&place.temp, &place.git, &place.folder] {
            self.temps.delete(folder).await;
        }
    }

    async fn clean_up(&self) {
        self.clean_up_at(Timestamp::now()).await;
    }

    async fn test(
        &self,
        work: &WorkPlace,
        stop: CancellationToken,
    ) -> Result<Cut<Tested>, Failure> {
        let (config, repo) = self.linked.settings_of(&work.repo).await?;
        let Some(command) = &repo.test else {
            let tree = self.tree(work).await?;
            return Ok(Cut::Done(Tested { tree, run: None }));
        };
        let limit = Duration::from_secs(u64::from(config.of_loop.minutes) * 60);
        let temps = self.temps.several().await?;
        let test = (command.as_str(), &repo);
        let tested = self.test_copy(work, &temps, test, limit, stop).await;
        self.temps.delete_all(&temps).await;
        tested
    }

    async fn guide(&self, work: &WorkPlace) -> Result<Guide, Failure> {
        let folders = self.linked.folders(&work.repo).await?;
        let main = main_of(&folders).await?;
        let mut guide = Guide::default();
        for name in GUIDES {
            match folders.store().file_at(&main, name).await {
                Ok(Some(text)) => guide.files.push((name.into(), text)),
                Ok(None) => {}
                Err(GitError::File { why, .. }) => {
                    let why = without_stop(&why);
                    guide.left_out.push(format!("{name}, since {why}"));
                }
                Err(error) => return Err(failed(error)),
            }
        }
        Ok(guide)
    }

    async fn newest(&self, work: &WorkPlace) -> Result<Newest, Failure> {
        let (folders, folder) = self.open(work).await?;
        let half = folders.half_merge(&folder).await.map_err(failed)?;
        let newest = folders.newest(&folder).await.map_err(failed)?;
        Ok(Newest {
            commit: sha(&newest.commit),
            parents: newest.parents.iter().map(sha).collect(),
            tree: tree_of(&newest.tree),
            open_merge: half.map(|half| tree_of(&half.tree)),
        })
    }

    async fn commit(
        &self,
        work: &WorkPlace,
        since: &Sha,
        files: &Tree,
        message: &str,
    ) -> Result<Option<Sha>, Failure> {
        let (folders, folder) = self.open(work).await?;
        let since = commit_of(since)?;
        let tested = crate::git::Tree::parse(&files.0);
        let agreed = AgreedFiles {
            tested: Some(tested.ok_or_else(|| question("Nobody knows which files were tested"))?),
            ..AgreedFiles::default()
        };
        let half = folders.half_merge(&folder).await.map_err(failed)?;
        let committed = match half {
            Some(half) => {
                let main = &half.main;
                folders.finish_merge(&folder, &since, main, &agreed).await
            }
            None => folders.commit_all(&folder, &since, message, &agreed).await,
        };
        let committed = committed.map_err(failed)?;
        Ok(committed.commit.as_ref().map(sha))
    }

    async fn inspect(&self, work: &WorkPlace) -> Result<Vec<WeakChange>, Failure> {
        // The last fetch can be hours ago, and what the checks use can have changed since.
        let folders = self.linked.newest(&work.repo).await?;
        let folder = folder_of(&folders, work).await?;
        let (_, repo) = self.linked.settings_of(&work.repo).await?;
        let main = main_of(&folders).await?;
        let command = repo.test.unwrap_or_default();
        inspect::weakened(&folders, &folder, &main, &command).await
    }

    async fn push(&self, work: &WorkPlace, commit: &Sha) -> Result<(), Failure> {
        let (folders, folder) = self.open(work).await?;
        let commit = commit_of(commit)?;
        let pushed = folders.push(&folder, &commit, &[], &[]).await;
        pushed.map_err(failed)
    }

    async fn remote(&self, work: &WorkPlace) -> Result<Option<Sha>, Failure> {
        let folders = self.linked.folders(&work.repo).await?;
        let store = folders.store();
        store.fetch().await.map_err(failed)?;
        let tip = store.tip(&work.branch).await.map_err(failed)?;
        Ok(tip.as_ref().map(sha))
    }

    async fn merge_main(&self, work: &WorkPlace, since: &Sha) -> Result<Merged, Failure> {
        let folders = self.linked.newest(&work.repo).await?;
        let folder = folder_of(&folders, work).await?;
        let (since, main) = (commit_of(since)?, main_of(&folders).await?);
        let merged = folders.merge_main(&folder, &since, &main).await;
        Ok(match merged.map_err(failed)? {
            MainMerged::Nothing => Merged::Nothing,
            MainMerged::Done(done) => Merged::Done {
                commit: done.commit.as_ref().map_or_else(|| sha(&since), sha),
                tree: tree_of(&done.tree),
            },
            MainMerged::Conflict { files, tree, .. } => Merged::Conflict {
                files: files
                    .iter()
                    .map(|file| clean(&file.to_string_lossy()))
                    .collect(),
                tree: tree_of(&tree),
            },
        })
    }

    async fn leave_merge(&self, work: &WorkPlace, head: Option<&Sha>) -> Result<(), Failure> {
        let (folders, folder) = self.open(work).await?;
        let Some(half) = folders.half_merge(&folder).await.map_err(failed)? else {
            return Ok(());
        };
        let is_other = |commit: &Commit| head.is_some_and(|head| sha(commit) != *head);
        let other =
            || question("The branch has other commits than before the merge of the main branch");
        if is_other(&half.ours) {
            return Err(other());
        }
        match folders.undo_merge(&folder).await.map_err(failed)? {
            // Somebody has rewritten the commit from before meanwhile.
            Some(undone) if is_other(&undone.to) => Err(other()),
            _ => Ok(()),
        }
    }
}

/// The folders with programs that the user has named. Without one of them the tests could
/// only fail, and an agent would try to repair that in the code.
async fn tools_of(repo: &RepoConfig) -> Result<Vec<PathBuf>, Failure> {
    let tools = repo.tools.clone();
    let home = std::env::home_dir();
    let find = move || {
        let found = tools
            .iter()
            .map(|folder| find_tool(folder, home.as_deref()));
        found.collect::<Result<Vec<_>, _>>()
    };
    let looked = on_disk(find);
    let looked = looked.await.map_err(|why| Failure {
        why: without_stop(&why),
        again: true,
    })?;
    looked.map_err(|why| Failure { why, again: true })
}

/// Where the folder really is. The settings can't know that for sure: it may have become a
/// link since.
fn find_tool(folder: &Path, home: Option<&Path>) -> Result<PathBuf, String> {
    let name = clean(&folder.to_string_lossy());
    let real = folder.canonicalize().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => format!(
            "The folder {name} is missing. Install its programs again, or correct \"tools\" in \
             your settings"
        ),
        kind => format!("The folder {name} can't be read: {kind}"),
    })?;
    if !real.is_dir() {
        return Err(format!(
            "{name} is no folder. Correct \"tools\" in your settings"
        ));
    }
    if real != folder && !is_link_above_home(folder, &real, home) {
        let real = clean(&real.to_string_lossy());
        return Err(format!(
            "{name} is a link to {real}. Write that folder under \"tools\" in your settings"
        ));
    }
    if home.is_some_and(|home| holds_logins(&real, home)) {
        return Err(format!("{name} {}", without_stop(HOLDS_LOGINS)));
    }
    Ok(real)
}

/// Whether only the home folder or one above it is a link. The system or its owner has made
/// that one, and all paths of the user lead through it.
fn is_link_above_home(folder: &Path, real: &Path, home: Option<&Path>) -> bool {
    let mut above = home.into_iter().flat_map(Path::ancestors);
    above.any(|above| {
        let below = folder.strip_prefix(above).ok();
        let real_above = above.canonicalize().ok();
        real_above
            .zip(below)
            .is_some_and(|(above, below)| above.join(below) == real)
    })
}

async fn folder_of(folders: &WorkFolders, work: &WorkPlace) -> Result<WorkFolder, Failure> {
    let folder = folders.find(&work.branch).await.map_err(failed)?;
    folder.ok_or_else(|| question("The work folder is gone. It was moved or deleted"))
}

async fn is_folder_quiet(folder: &WorkFolder) -> Result<bool, Failure> {
    look_at_programs(folder, quiet::is_quiet).await
}

async fn look_at_programs(
    folder: &WorkFolder,
    look: fn(&Path) -> io::Result<bool>,
) -> Result<bool, Failure> {
    let path = folder.path().to_path_buf();
    let looked = on_disk(move || look(&path)).await;
    let looked = looked.map_err(|why| Failure {
        why: without_stop(&why),
        again: true,
    })?;
    looked.map_err(|error| Failure {
        why: format!("The programs that run here can't be listed: {error}"),
        again: true,
    })
}

/// Moves the folder of a work that was dropped to the trash, where it stays for two weeks.
/// It can be of an old main branch. Only one that nobody has changed: the rest is a
/// question, also files that Git ignores, since they can be all that the user has of them.
async fn make_room(folders: &WorkFolders, folder: &WorkFolder) -> Result<(), Failure> {
    let path = folder.path().display();
    let move_it = |what| {
        format!(
            "There are {what} from earlier in the work folder {path}. Move it elsewhere, then go on"
        )
    };
    if !is_folder_quiet(folder).await? {
        return Err(Failure {
            why: format!("A program from earlier still runs in the work folder {path}"),
            again: true,
        });
    }
    if look_at_programs(folder, quiet::has_visitor).await? {
        return Err(question(format!(
            "A terminal or another program is still open in the work folder {path}. Close it, \
             then go on"
        )));
    }
    // Commits of an agent that nobody has taken over yet are changes too.
    folders.import(folder).await.map_err(failed)?;
    if untouched(folders, folder).await?.is_none() {
        return Err(question(move_it("changes")));
    }
    match folders.remove(folder, &Agreed::default(), None).await {
        Ok(_) => Ok(()),
        Err(Kept::Busy(busy)) => Err(failed(busy.into())),
        Err(Kept::Unknown(error)) => Err(failed(error)),
        Err(Kept::Ignored(_)) => Err(question(move_it("files that Git ignores"))),
        Err(_) => Err(question(move_it("changes"))),
    }
}

/// The newest commit of the main branch at the last fetch.
async fn main_of(folders: &WorkFolders) -> Result<Commit, Failure> {
    let name = &folders.store().repo().default_branch;
    let tip = folders.store().tip(name).await.map_err(failed)?;
    tip.ok_or_else(|| Failure {
        why: format!("The repo has no branch {} any more", clean(name)),
        again: true,
    })
}

/// The folder as if it was new, unless somebody has changed something in it. Files that
/// Git ignores don't count.
async fn untouched(folders: &WorkFolders, folder: &WorkFolder) -> Result<Option<Start>, Failure> {
    let main = main_of(folders).await?;
    let state = folders.state(folder, Some(&main)).await.map_err(failed)?;
    let is_new = state.head == Head::Branch(folder.branch().into())
        && state.doing.is_none()
        && state.changed == 0
        && state.untracked == 0
        && state.repos.is_empty()
        && state.unseen.is_empty()
        && state.ahead == Some(0);
    if !is_new {
        return Ok(None);
    }
    let newest = folders.newest(folder).await.map_err(failed)?;
    Ok(Some(start(&newest)))
}

fn start(newest: &crate::git::Newest) -> Start {
    Start {
        base: sha(&newest.commit),
        tree: tree_of(&newest.tree),
    }
}

fn sha(commit: &Commit) -> Sha {
    Sha(commit.to_string())
}

fn tree_of(tree: &crate::git::Tree) -> Tree {
    Tree(tree.to_string())
}

fn commit_of(sha: &Sha) -> Result<Commit, Failure> {
    Commit::parse(&sha.0).ok_or_else(|| question("Nobody knows which commit it is about"))
}

fn result_of(tree: Tree, command: &str, end: TestEnd) -> Result<Cut<Tested>, Failure> {
    match end.how {
        TestStop::Stopped => Ok(Cut::Stopped),
        TestStop::DiskFull => Err(Failure {
            why: "The disk is nearly full, so the tests were stopped".into(),
            again: true,
        }),
        // An agent can have written a loop without an end, and can repair it.
        TestStop::TimeUp | TestStop::Ended => Ok(Cut::Done(Tested {
            tree,
            run: Some(TestRun {
                command: command.into(),
                end,
            }),
        })),
    }
}

fn without_stop(text: &str) -> String {
    text.trim_end_matches('.').into()
}

#[cfg(test)]
pub(in crate::engine::hosting) mod tests;
