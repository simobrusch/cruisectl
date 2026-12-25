//! Takes over the commits of an agent.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use super::deadline::Deadline;
use super::error::GitError;
use super::repo::Commit;
use super::sizes::{Limits, check_sizes};
use super::stand_in::StandIn;
use super::state::{check_idle, leads_to, on_branch, own_tip};
use super::submodules::changed_submodules;
use super::switch::{check_staged, switch};
use super::transfer::{pack, receive};
use super::work_folder::{WorkFolder, WorkFolders};

/// Names the commit of an agent that waits for the user, so that Git keeps it.
pub(super) const WAITING: &str = "refs/agent/head";

/// What an import did with the branch of the work folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Imported {
    Nothing,
    Commits {
        from: Commit,
        to: Commit,
    },
    /// Both sides have commits that the other one lacks. Nothing changed, but
    /// `theirs` is there as `refs/agent/head` for a merge by the user.
    Diverged {
        ours: Commit,
        theirs: Commit,
    },
    /// The commits add submodules or change which commit those have. Nothing
    /// changed. If the user agrees, see [`WorkFolders::import_submodules`].
    NeedsYou {
        submodules: Vec<PathBuf>,
    },
}

impl WorkFolders {
    /// Takes over the commits that the agent made on the branch of the story.
    /// The files are the same already, so only the branch and the index of the
    /// work folder change. If the user has staged something, it is
    /// [`GitError::Staged`] and nothing changes.
    pub async fn import(&self, folder: &WorkFolder) -> Result<Imported, GitError> {
        self.import_submodules(folder, &[]).await
    }

    /// Like [`WorkFolders::import`], after the user agreed to the changes of
    /// these submodules. If there are others by now, they are returned again.
    pub async fn import_submodules(
        &self,
        folder: &WorkFolder,
        agreed: &[PathBuf],
    ) -> Result<Imported, GitError> {
        let _lock = self.lock(&folder.branch).await?;
        let deadline = Deadline::new(folder, self.store.git.times.story);
        deadline.limit(self.look_after(folder)).await?;
        self.import_locked(folder, agreed, &deadline).await
    }

    pub(super) async fn import_locked(
        &self,
        folder: &WorkFolder,
        agreed: &[PathBuf],
        deadline: &Deadline,
    ) -> Result<Imported, GitError> {
        let imported = deadline.limit(self.receive(folder, agreed)).await?;
        if let Imported::Commits { from, to } = &imported {
            let own = StandIn::of_folder(&self.store, &folder.path).await?;
            switch(&own, folder, from, to, deadline).await?;
        }
        Ok(imported)
    }

    /// Does everything but to move the branch.
    async fn receive(&self, folder: &WorkFolder, agreed: &[PathBuf]) -> Result<Imported, GitError> {
        let git = self.agent_of(&folder.branch);
        if !git.exists() {
            return Ok(Imported::Nothing);
        }
        check_idle(&folder.data()).await?;
        let agent = StandIn::of_agent(&self.store, &git).await?;
        let Some(theirs) = own_tip(&agent, &folder.branch).await? else {
            return Ok(Imported::Nothing);
        };
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        let ours = own_tip(&own, &folder.branch).await?;
        let ours = ours.ok_or_else(|| GitError::NoCommit(format!("on {}", folder.branch)))?;
        if leads_to(&own, &theirs, &ours).await? {
            return Ok(Imported::Nothing);
        }
        // Later there would be no way to tell what the user had staged.
        if on_branch(&own, &folder.branch).await? {
            check_staged(&own, &ours, &folder.data().join("index")).await?;
        }
        let known = self.known_to_both(&agent, &ours).await?;
        let wanted = format!("{theirs}\n{known}");
        check_sizes(&agent, &wanted, Limits::default()).await?;
        let packed = pack(&agent, &wanted, None).await?;
        receive(
            &self.store,
            &own,
            &packed,
            std::slice::from_ref(&theirs),
            &known,
        )
        .await?;
        if !leads_to(&own, &ours, &theirs).await? {
            set_ref(&own, WAITING, &theirs).await?;
            return Ok(Imported::Diverged { ours, theirs });
        }
        let known = format!("{}^{ours}\n", self.store.without_known().await?);
        let submodules = changed_submodules(&own, &theirs, &known).await?;
        if submodules.iter().any(|path| !agreed.contains(path)) {
            set_ref(&own, WAITING, &theirs).await?;
            return Ok(Imported::NeedsYou { submodules });
        }
        Ok(Imported::Commits {
            from: ours,
            to: theirs,
        })
    }

    /// Lines that leave out what both sides have. The agent may have lost the
    /// commit it started from, or the user may have made a new one since.
    async fn known_to_both(&self, agent: &StandIn<'_>, ours: &Commit) -> Result<String, GitError> {
        let mut known = self.store.without_known().await?;
        let exists = agent.call(["cat-file", "-e", ours.as_str()]);
        if agent.answer(&exists).await?.code == Some(0) {
            let _ = writeln!(known, "^{ours}");
        }
        Ok(known)
    }
}

pub(super) async fn set_ref(
    own: &StandIn<'_>,
    name: &str,
    commit: &Commit,
) -> Result<(), GitError> {
    let words = ["update-ref", "--no-deref", name, commit.as_str()];
    own.ask(&own.call(words)).await.map(drop)
}

pub(super) async fn drop_ref(own: &StandIn<'_>, name: &str) -> Result<(), GitError> {
    let words = ["update-ref", "--no-deref", "-d", name];
    own.ask(&own.call(words)).await.map(drop)
}

/// Where the Git folder of an agent is while its work folder is in the trash.
pub(super) const AGENT: &str = ".git/agent.git";

pub(super) fn in_trash(folder: &Path) -> PathBuf {
    folder.join(AGENT)
}
