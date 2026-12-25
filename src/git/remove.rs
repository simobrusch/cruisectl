//! Removes a work folder once nothing is only there, or the user agreed.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use jiff::Timestamp;

use super::call::Call;
use super::create::START;
use super::error::{Busy, GitError};
use super::files::on_disk;
use super::lost::{LostCommit, lost_commits};
use super::nested::repos_in;
use super::program::failure;
use super::repo::Commit;
use super::staged::LeftBehind;
use super::stand_in::StandIn;
use super::state::{check_idle, leads_to, look, own_tip};
use super::trash::Trashed;
use super::walk::{Entry, Place};
use super::work_folder::{WorkFolder, WorkFolders};

/// Why a work folder, or the old Git folder of an agent, is still there. Nothing
/// in it was touched.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Kept {
    #[error("The work folder has changes that are not committed ({0}).")]
    Changes(usize),
    #[error("The work folder has new files that are not committed ({0}).")]
    Untracked(usize),
    /// A repo in the work folder can have commits of its own.
    #[error("The work folder has other Git repos in it, such as {}.", .0[0].display())]
    Repos(Vec<PathBuf>),
    #[error("The work folder has commits that are not at the remote.")]
    Unpushed,
    /// To remove these too, hand them in.
    #[error(
        "There are commits that no branch has any more, or files that an agent \
         has only staged, and they are not at the remote ({}).", .0.count()
    )]
    Forgotten(Forgotten),
    #[error(transparent)]
    Busy(Busy),
    /// Everything else is safe. To remove these too, hand them in.
    #[error("The work folder has files that Git ignores ({}).", .0.count)]
    Ignored(Ignored),
    /// Not even Git can work with such long paths. To remove them, hand them in.
    #[error(
        "The work folder has so many folders inside of each other that nobody \
         looked at what is in {}.", .0[0].display()
    )]
    TooDeep(Vec<PathBuf>),
    /// It could not be found out whether something would get lost.
    #[error(transparent)]
    Unknown(GitError),
}

impl From<GitError> for Kept {
    fn from(error: GitError) -> Self {
        match error {
            GitError::Busy(busy) => Self::Busy(busy),
            error => Self::Unknown(error),
        }
    }
}

/// The ignored files at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ignored {
    /// A folder stands for all that is in it.
    pub paths: Vec<PathBuf>,
    /// All files, also those in the folders.
    pub count: usize,
    pub newest: Option<Timestamp>,
}

/// For example what commits were before they were amended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Forgotten {
    /// In the user's Git folder.
    pub own: Vec<LostCommit>,
    /// In the Git folder of the agent, or taken from there.
    pub agent: LeftBehind,
}

impl Forgotten {
    pub fn count(&self) -> usize {
        self.ids().count()
    }

    pub fn ids(&self) -> impl Iterator<Item = &Commit> {
        let own = self.own.iter().map(|commit| &commit.id);
        own.chain(self.agent.ids())
    }
}

/// What the user agreed to lose, as earlier calls of [`WorkFolders::remove`]
/// returned it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Agreed {
    /// From [`Kept::Ignored`]. If they have changed since, that is returned
    /// again.
    pub ignored: Option<Ignored>,
    /// The IDs from [`Kept::Forgotten`]. If there are others by now, all are
    /// returned again.
    pub forgotten: Vec<Commit>,
    /// From [`Kept::TooDeep`].
    pub too_deep: Vec<PathBuf>,
}

/// The story's pull request was merged, says GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    /// The newest commit of the branch that was merged.
    pub head: Commit,
}

impl WorkFolders {
    /// Moves the work folder to the trash if all its work is committed and at
    /// the remote, which is asked right now.
    ///
    /// With `merged`, the branch counts as pushed if it is still at that commit, although the remote may have
    /// deleted it. The Git folder of the agent counts as well, and goes to the
    /// trash too. No agent may still be running in the work folder.
    pub async fn remove(
        &self,
        folder: &WorkFolder,
        agreed: &Agreed,
        merged: Option<&Merged>,
    ) -> Result<Trashed, Kept> {
        let _lock = self.enter(folder).await?;
        let began = Timestamp::now();
        self.store.fetch().await?;
        check_idle(&folder.data()).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        let ignored = check_files(folder, &own, agreed).await?;
        let mut known = self.store.without_known().await?;
        let tip = own_tip(&own, &folder.branch).await?;
        if let (Some(tip), Some(merged)) = (&tip, merged)
            && *tip == merged.head
        {
            known = format!("{known}^{tip}\n");
        }
        let forgotten = self
            .find_forgotten(folder, &own, tip.as_ref(), known)
            .await?;
        if forgotten.ids().any(|id| !agreed.forgotten.contains(id)) {
            return Err(Kept::Forgotten(forgotten));
        }
        if ignored.count > 0 && agreed.ignored.as_ref() != Some(&ignored) {
            return Err(Kept::Ignored(ignored));
        }
        Ok(self.move_to_trash(folder, began).await?)
    }

    /// Fails if a commit on a branch, a tag or a stash is only here or in the
    /// Git folder of the agent.
    async fn find_forgotten(
        &self,
        folder: &WorkFolder,
        own: &StandIn<'_>,
        ours: Option<&Commit>,
        mut known: String,
    ) -> Result<Forgotten, Kept> {
        let agent = self.agent_of(&folder.branch);
        let mut forgotten = Forgotten::default();
        let known_here = self.check_commits(own, &known).await?;
        if agent.exists() {
            let agent = self.open_agent(&agent).await?;
            let theirs = own_tip(&agent, &folder.branch).await?;
            if let (Some(theirs), Some(ours)) = (&theirs, ours)
                && leads_to(own, theirs, ours).await?
            {
                known = format!("{known}^{theirs}\n");
            }
            let known = self.check_commits(&agent, &known).await?;
            forgotten.agent = LeftBehind {
                commits: lost_commits(&agent, &FORGOTTEN, &known, theirs.as_ref()).await?,
                staged: self.only_staged(&agent, Some(own)).await?,
            };
        }
        let found = lost_commits(own, &FORGOTTEN, &known_here, ours).await?;
        forgotten.own = found;
        Ok(forgotten)
    }

    /// Fails if the agent is in the middle of something, or has submodules.
    async fn open_agent(&self, git: &Path) -> Result<StandIn<'_>, Kept> {
        check_idle(git).await?;
        let repos = repos_of_agent(git).await?;
        if !repos.is_empty() {
            return Err(Kept::Repos(repos));
        }
        Ok(StandIn::of_agent(&self.store, git).await?)
    }

    /// Fails if any branch, tag or stash is only here. Returns all that is not
    /// only here.
    async fn check_commits(&self, stand_in: &StandIn<'_>, known: &str) -> Result<String, Kept> {
        let known = known.to_string() + &self.start_of(stand_in).await?;
        if has_more(stand_in, &OWN, &known).await? {
            return Err(Kept::Unpushed);
        }
        let known = known + &self.cloned_ones(stand_in).await?;
        let all = ["--exclude=refs/agent/*", "--all"];
        if has_more(stand_in, &all, &known).await? {
            return Err(Kept::Unpushed);
        }
        Ok(known)
    }

    /// Lines that leave out what came with the clone, even if the remote has
    /// deleted it since. The name proves nothing, but the store never gets a
    /// commit from a clone that wasn't at the remote.
    pub(super) async fn cloned_ones(&self, stand_in: &StandIn<'_>) -> Result<String, GitError> {
        let names = ["refs/remotes", "refs/tags", START];
        self.names_in_store(stand_in, &names).await
    }

    /// Lines that leave out the commit that the clone started from.
    async fn start_of(&self, stand_in: &StandIn<'_>) -> Result<String, GitError> {
        self.names_in_store(stand_in, &[START]).await
    }

    async fn names_in_store(
        &self,
        stand_in: &StandIn<'_>,
        names: &[&str],
    ) -> Result<String, GitError> {
        let call = stand_in.call(["for-each-ref", "--format=%(objectname)"]);
        let call = names.iter().fold(call, Call::path);
        let found = stand_in.ask(&call).await?;
        let call = self.store.call(["cat-file", "--batch-check=%(objectname)"]);
        let call = call.input(stand_in.list(&found)?);
        let there = self.store.git.ask(&call).await?;
        let there = String::from_utf8_lossy(&there);
        let there = there.lines().filter_map(Commit::parse);
        Ok(there.map(|id| format!("^{id}\n")).collect())
    }
}

/// Fails if there is work in the files that is not committed. Returns the ones
/// that Git ignores.
async fn check_files(
    folder: &WorkFolder,
    own: &StandIn<'_>,
    agreed: &Agreed,
) -> Result<Ignored, Kept> {
    let status = look(&folder.path, own).await?;
    if !status.changed.is_empty() {
        return Err(Kept::Changes(status.changed.len()));
    }
    if !status.untracked.is_empty() {
        return Err(Kept::Untracked(status.untracked.len()));
    }
    let path = folder.path.clone();
    let (repos, unseen, ignored) = on_disk(move || {
        let found = Place::open(&path).and_then(|place| {
            let mut repos = data_in(&path.join(".git"), Path::new(".git"))?;
            let inside = repos_in(&place)?;
            repos.extend(inside.repos);
            Ok((repos, inside.unseen, count(&place, status.ignored)?))
        });
        found.map_err(|error| GitError::file(&path, &error))
    })
    .await?;
    if !repos.is_empty() {
        return Err(Kept::Repos(repos));
    }
    if let Some(closed) = unseen.closed.first() {
        let closed = folder.path.join(closed);
        let error = GitError::file(closed, &ErrorKind::PermissionDenied.into());
        return Err(Kept::Unknown(error));
    }
    if !unseen.too_deep.is_empty() && agreed.too_deep != unseen.too_deep {
        return Err(Kept::TooDeep(unseen.too_deep));
    }
    Ok(ignored)
}

/// Everything but the names that came with the clone.
const OWN: [&str; 4] = [
    "--exclude=refs/remotes/*",
    "--exclude=refs/tags/*",
    "--exclude=refs/agent/*",
    "--all",
];
/// Commits that no branch, tag or stash has.
const FORGOTTEN: [&str; 2] = ["--glob=refs/agent/*", "--reflog"];

/// Whether there is anything that isn't `known`. What is known can be missing
/// here: the agent has its own objects.
pub(super) async fn has_more(
    stand_in: &StandIn<'_>,
    which: &[&str],
    known: &str,
) -> Result<bool, GitError> {
    let words = [
        "rev-list",
        "--objects",
        "--max-count=1",
        "--ignore-missing",
        "--stdin",
    ];
    let call = which.iter().fold(stand_in.call(words), Call::path).long();
    let call = call.input(stand_in.list(known.as_bytes())?);
    let answer = stand_in.answer(&call).await?;
    // It only warns about a branch that it can't read, and leaves it out.
    if answer.code != Some(0) || !answer.errors.is_empty() {
        return Err(failure(&answer));
    }
    Ok(!answer.text.is_empty())
}

pub(super) async fn repos_of_agent(git: &Path) -> Result<Vec<PathBuf>, GitError> {
    let git = git.to_path_buf();
    on_disk(move || data_in(&git, &git).map_err(|error| GitError::file(&git, &error))).await
}

/// Submodules and further worktrees have commits of their own in a Git folder.
/// `shown` takes its place in the result.
fn data_in(data: &Path, shown: &Path) -> std::io::Result<Vec<PathBuf>> {
    let place = Place::open(data)?;
    let mut found = Vec::new();
    for name in ["modules", "worktrees"] {
        match place.below(Path::new(name)) {
            Ok(inside) => {
                let names = inside.names()?;
                found.extend(names.iter().map(|inner| shown.join(name).join(inner)));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(found)
}

fn count(place: &Place, paths: Vec<PathBuf>) -> std::io::Result<Ignored> {
    let mut ignored = Ignored::default();
    let mut add = |entry: &Entry| {
        ignored.count += usize::from(!entry.is_folder);
        ignored.newest = ignored.newest.max(entry.changed);
    };
    for path in &paths {
        let entry = place.entry(path)?;
        add(&entry);
        if entry.is_folder {
            let folder = place.below(path)?;
            folder.walk(&mut add)?;
        }
    }
    Ok(Ignored { paths, ..ignored })
}
