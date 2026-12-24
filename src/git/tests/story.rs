//! A story in its work folder, and a main branch that moves on.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use super::world::World;
use crate::git::{
    Commit, Committed, ForgottenMerge, GitError, MainMerged, Refused, StillOpen, Tree, Undone,
    WorkFolder,
};

/// The user, as in the settings. The variables of `World` name someone else.
pub const WHO: &str = "Robin <robin@example.com>";

pub struct Story {
    pub world: World,
    pub folder: WorkFolder,
    pub start: Commit,
}

impl Story {
    pub async fn new() -> Self {
        Self::in_world(World::new().await).await
    }

    pub async fn in_world(world: World) -> Self {
        world.append(
            "home/settings",
            "[user]\nname = Robin\nemail = robin@example.com",
        );
        let folder = world.create().await;
        let start = world.commit_of(folder.path(), "HEAD");
        Self {
            world,
            folder,
            start,
        }
    }

    /// With files that main has from the start.
    pub async fn with_files(files: &[(&str, &str)]) -> Self {
        let story = Self::in_world(World::new().await).await;
        story.main_moves(files, &[]).await;
        let trashed = story.world.remove(&story.folder).await;
        trashed.expect("should remove");
        Self::in_world(story.world).await
    }

    pub fn path(&self, file: impl AsRef<Path>) -> PathBuf {
        self.folder.path().join(file)
    }

    pub fn write(&self, file: impl AsRef<Path>, text: impl AsRef<[u8]>) {
        let file = self.path(file);
        fs::create_dir_all(file.parent().expect("folder")).expect("folder");
        fs::write(file, text).expect("write");
    }

    pub fn read(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.path(file)).ok()
    }

    pub fn git(&self, words: &[&str]) -> String {
        self.world.git_in(self.folder.path(), words)
    }

    pub fn head(&self) -> Commit {
        self.world
            .commit_of(self.folder.path(), super::world::BRANCH)
    }

    pub fn parents(&self, commit: &Commit) -> Vec<Commit> {
        let ids = self.git(&["show", "--no-patch", "--format=%P", commit.as_str()]);
        ids.split_whitespace().filter_map(Commit::parse).collect()
    }

    pub fn tree_of(&self, commit: &Commit) -> Tree {
        let id = self.git(&["rev-parse", &format!("{commit}^{{tree}}")]);
        Tree::parse(&id).expect("tree")
    }

    /// The names of all files in a commit or tree.
    pub fn files_in(&self, name: &str) -> Vec<String> {
        let names = self.git(&["ls-tree", "-r", "--name-only", name]);
        names.lines().map(str::to_string).collect()
    }

    pub async fn tree(&self) -> Tree {
        let tree = self.world.folders.tree(&self.folder).await;
        tree.expect("should read the files")
    }

    pub async fn try_commit(&self, since: &Commit) -> Result<Committed, GitError> {
        let folders = &self.world.folders;
        folders.commit_all(&self.folder, since, "work", &[]).await
    }

    pub async fn commit(&self, since: &Commit) -> Commit {
        let committed = self.try_commit(since).await.expect("should commit");
        committed.commit.expect("a commit")
    }

    /// Changes files of main, deletes others, and lets the store know.
    pub async fn main_moves(&self, files: &[(&str, &str)], gone: &[&str]) -> Commit {
        for (name, text) in files {
            self.world.write(&format!("repo/{name}"), text);
        }
        for name in gone {
            fs::remove_file(self.world.path("repo").join(name)).expect("delete");
        }
        self.world.git_in("repo", &["add", "--all", "--force"]);
        self.push_main("main moves").await
    }

    /// Commits what is staged in the repo of the user, as main.
    pub async fn push_main(&self, message: &str) -> Commit {
        self.world
            .git_in("repo", &["commit", "--quiet", "-m", message]);
        self.world
            .git_in("repo", &["push", "--quiet", "origin", "main"]);
        self.world.folders.store().fetch().await.expect("fetch");
        self.world.commit_of("remote", "main")
    }

    pub async fn merge(&self, since: &Commit, main: &Commit) -> Result<MainMerged, GitError> {
        let folders = &self.world.folders;
        folders.merge_main(&self.folder, since, main).await
    }

    pub async fn finish(&self, since: &Commit, main: &Commit) -> Result<Committed, GitError> {
        let folders = &self.world.folders;
        folders.finish_merge(&self.folder, since, main, &[]).await
    }

    pub async fn undo(&self) -> Option<Undone> {
        let undone = self.world.folders.undo_merge(&self.folder).await;
        undone.expect("should undo")
    }

    pub async fn forget(
        &self,
        agreed: Option<&StillOpen>,
    ) -> Result<Option<ForgottenMerge>, GitError> {
        let folders = &self.world.folders;
        folders.forget_merge(&self.folder, agreed).await
    }

    /// What is still open in the merge that waits.
    pub async fn still_open(&self) -> StillOpen {
        match self.forget(None).await {
            Err(GitError::Refused(Refused::StillOpen(open))) => open,
            forgotten => panic!("{forgotten:?}"),
        }
    }

    /// A Git that does this first. Returns the value for `PATH` to find it.
    pub fn with_git(&self, before: &str) -> OsString {
        let all = std::env::var_os("PATH").unwrap_or_default();
        let mut files = std::env::split_paths(&all).map(|folder| folder.join("git"));
        let real = files.find(|file| file.is_file()).expect("git");
        let text = format!("{before}\nexec '{}' \"$@\"", real.display());
        self.world.script("stop/git", &text);
        let folders = [self.world.path("stop")].into_iter();
        let folders = folders.chain(std::env::split_paths(&all));
        std::env::join_paths(folders).expect("path")
    }

    /// With plain Git, where our push would refuse.
    pub async fn push_by_hand(&self) {
        let remote = self.world.path("remote").display().to_string();
        let target = format!("HEAD:refs/heads/{}", super::world::BRANCH);
        self.git(&["push", "--quiet", &remote, &target]);
        self.world.folders.store().fetch().await.expect("fetch");
    }

    pub fn status(&self) -> String {
        self.git(&["status", "--porcelain"])
    }
}

/// Put together, or scanners take this file for one with keys.
pub fn key_file(kind: &str) -> String {
    format!("-----BEGIN {kind}-----\nnot a real one\n")
}
