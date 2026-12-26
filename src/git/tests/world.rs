//! A linked repo, its remote, and a user with their own settings.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

use crate::git::program::Times;
use crate::git::{
    Address, AgentGit, Agreed, Commit, Git, GitError, Kept, Repo, RepoName, Store, Trashed,
    WorkFolder, WorkFolders,
};

pub const BRANCH: &str = "feat/PAY-142-round-totals";

pub struct World {
    // Removed when the test ends.
    _folder: TempDir,
    pub root: PathBuf,
    pub git: Git,
    pub folders: WorkFolders,
    pub repo: Repo,
}

impl World {
    pub async fn new() -> Self {
        Self::with_repo(&["init", "--quiet", "--initial-branch=main"]).await
    }

    /// With a repo that this command creates.
    pub async fn with_repo(init: &[&str]) -> Self {
        let folder = TempDir::new().expect("temp dir");
        let root = folder.path().canonicalize().expect("path");
        for name in ["home", "repo", "remote", "data", "bin"] {
            fs::create_dir(root.join(name)).expect("folder");
        }
        fs::write(root.join("home/settings"), "").expect("settings");
        let git = Git::with_environment(environment(&root, &[]), Times::default());
        let git = git.await.expect("git");
        let repo = Repo {
            name: RepoName::parse("shop/pay").expect("name"),
            path: root.join("repo"),
            address: Address::parse(root.join("remote").to_str().expect("text")).expect("address"),
            default_branch: "main".to_string(),
        };
        fill(&root, init);
        let store = Store::link(git.clone(), &root.join("data"), &repo).await;
        Self {
            folders: WorkFolders::new(store.expect("link")),
            _folder: folder,
            root,
            git,
            repo,
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    pub fn write(&self, name: &str, text: &str) {
        let file = self.root.join(name);
        fs::create_dir_all(file.parent().expect("folder")).expect("folder");
        fs::write(file, text).expect("write");
    }

    pub fn append(&self, name: &str, text: &str) {
        let old = fs::read_to_string(self.root.join(name)).unwrap_or_default();
        self.write(name, &format!("{old}\n{text}\n"));
    }

    /// Another process writes the file: a test that starts a program at the
    /// same time would keep it open, and then nobody can run it.
    pub fn script(&self, name: &str, text: &str) -> PathBuf {
        let file = self.root.join(name);
        fs::create_dir_all(file.parent().expect("folder")).expect("folder");
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", "printf '%s' \"$1\" > \"$0\" && chmod 755 \"$0\""]);
        shell.arg(&file).arg(format!("#!/bin/sh\n{text}\n"));
        assert!(shell.status().expect("shell").success());
        file
    }

    /// Runs Git as the user or an agent would, with all settings of the repo.
    pub fn try_git(&self, folder: impl AsRef<Path>, words: &[impl AsRef<OsStr>]) -> Output {
        try_git(&self.root, folder, words)
    }

    pub fn git_in(&self, folder: impl AsRef<Path>, words: &[&str]) -> String {
        git_in(&self.root, folder, words)
    }

    pub fn commit_of(&self, folder: impl AsRef<Path>, name: &str) -> Commit {
        let id = self.git_in(folder, &["rev-parse", "--verify", name]);
        Commit::parse(&id).expect("commit")
    }

    pub fn has_branch(&self, folder: &str, branch: &str) -> bool {
        let name = format!("refs/heads/{branch}");
        let words = ["show-ref", "--verify", "--quiet", &name];
        self.try_git(folder, &words).status.success()
    }

    /// Links the repo as it is now, for a user with more variables or less
    /// patience.
    pub async fn link_with(&mut self, more: &[(&str, &OsStr)], times: Times) {
        let git = Git::with_environment(environment(&self.root, more), times);
        self.git = git.await.expect("git");
        self.link().await;
    }

    pub async fn link(&mut self) {
        let store = Store::link(self.git.clone(), &self.path("data"), &self.repo).await;
        self.folders = WorkFolders::new(store.expect("link"));
    }

    /// As after a new start of the program.
    pub async fn start_again(&mut self) {
        let store = Store::open(self.git.clone(), &self.path("data"), &self.repo).await;
        self.folders = WorkFolders::new(store.expect("open"));
    }

    /// All folders as they are now, for [`Self::rewind`].
    pub fn save(&self) -> TempDir {
        let saved = TempDir::new().expect("temp dir");
        copy_all(&self.root, saved.path());
        saved
    }

    /// Puts all folders back and starts the program again. To make a new world
    /// takes dozens of calls of Git, so a test that begins again and again from
    /// the same place saves most of its time.
    pub async fn rewind(&mut self, saved: &TempDir) {
        for entry in fs::read_dir(&self.root).expect("folder") {
            let path = entry.expect("entry").path();
            // The folder that a link leads to isn't ours.
            let is_folder = fs::symlink_metadata(&path).expect("entry").is_dir();
            let deleted = if is_folder {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            deleted.expect("delete");
        }
        copy_all(saved.path(), &self.root);
        self.start_again().await;
    }

    pub async fn create(&self) -> WorkFolder {
        self.create_for(BRANCH).await
    }

    pub async fn create_for(&self, branch: &str) -> WorkFolder {
        let base = self.commit_of("remote", "main");
        let created = self.folders.create(branch, &base).await;
        created.expect("should create").folder
    }

    /// Commits a file in a work folder.
    pub fn work(&self, folder: &WorkFolder, file: &str) -> Commit {
        fs::write(folder.path().join(file), file).expect("write");
        self.git_in(folder.path(), &["add", "--", file]);
        self.git_in(folder.path(), &["commit", "--quiet", "-m", file]);
        self.commit_of(folder.path(), "HEAD")
    }

    pub async fn prepare(&self, folder: &WorkFolder) -> AgentGit {
        let agent = self.folders.prepare_agent(folder).await;
        agent.expect("should prepare")
    }

    /// Whether a shell script of the agent ends well.
    pub fn agent_runs(&self, agent: &AgentGit, script: &str) -> bool {
        let command = &mut in_sandbox(&self.root, agent);
        let status = command.args(["/bin/sh", "-c", script]).output();
        status.expect("bwrap").status.success()
    }

    /// Runs Git as the agent does.
    pub fn agent_git(&self, agent: &AgentGit, words: &[&str]) -> String {
        let command = &mut in_sandbox(&self.root, agent);
        let output = command.arg("git").args(words).output().expect("bwrap");
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{words:?}: {errors}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    /// The agent commits a file.
    pub fn agent_work(&self, agent: &AgentGit, file: &str) -> Commit {
        fs::write(agent.folder.join(file), file).expect("write");
        self.agent_git(agent, &["add", "--", file]);
        self.agent_git(agent, &["commit", "--quiet", "-m", file]);
        let id = self.agent_git(agent, &["rev-parse", "HEAD"]);
        Commit::parse(&id).expect("commit")
    }

    /// Pushes what is checked out.
    pub async fn push(&self, folder: &WorkFolder) -> Result<Commit, GitError> {
        let commit = self.commit_of(folder.path(), "HEAD");
        let pushed = self.folders.push(folder, &commit, &[], &[]).await;
        pushed.map(|()| commit)
    }

    pub async fn remove(&self, folder: &WorkFolder) -> Result<Trashed, Kept> {
        let agreed = Agreed::default();
        self.folders.remove(folder, &agreed, None).await
    }

    pub async fn pushed(&self) -> WorkFolder {
        let folder = self.create().await;
        self.work(&folder, "round.rs");
        self.push(&folder).await.expect("should push");
        folder
    }

    /// Someone else pushes a commit to a branch.
    pub fn colleague_pushes(&self, branch: &str) -> Commit {
        self.git_in("", &["clone", "--quiet", "remote", "colleague"]);
        let start = format!("origin/{branch}");
        self.git_in("colleague", &["checkout", "--quiet", "-B", branch, &start]);
        self.write("colleague/other.rs", "other\n");
        self.git_in("colleague", &["add", "."]);
        self.git_in("colleague", &["commit", "--quiet", "-m", "other"]);
        self.git_in("colleague", &["push", "--quiet", "origin", branch]);
        self.commit_of("colleague", "HEAD")
    }

    /// Nothing of ours may stay behind in the folder of this start. The lock
    /// of it does.
    pub fn leftovers(&self) -> usize {
        let starts = fs::read_dir(self.path("data/git/scratch")).expect("folder");
        let folders = starts.filter_map(|start| fs::read_dir(start.ok()?.path()).ok());
        let names = folders
            .flatten()
            .map(|entry| entry.expect("entry").file_name());
        names.filter(|name| name != "lock").count()
    }
}

/// With the times, rights and links of all files.
fn copy_all(from: &Path, to: &Path) {
    let status = Command::new("cp")
        .arg("-a")
        .arg(from.join("."))
        .arg(to)
        .status();
    assert!(status.expect("cp").success());
}

/// The user's repo with one commit, which the remote has as well.
fn fill(root: &Path, init: &[&str]) {
    let bare: Vec<&str> = init.iter().copied().chain(["--bare"]).collect();
    git_in(root, "remote", &bare);
    git_in(root, "repo", init);
    for (name, text) in [
        ("total.rs", "one\n"),
        ("src/tax.rs", "two\n"),
        (".gitignore", "target\n*.log\n"),
    ] {
        let file = root.join("repo").join(name);
        fs::create_dir_all(file.parent().expect("folder")).expect("folder");
        fs::write(file, text).expect("write");
    }
    let remote = root.join("remote");
    let remote = remote.to_str().expect("text");
    git_in(root, "repo", &["add", "."]);
    git_in(root, "repo", &["commit", "--quiet", "-m", "start"]);
    git_in(root, "repo", &["remote", "add", "origin", remote]);
    git_in(root, "repo", &["push", "--quiet", "origin", "main"]);
}

fn try_git(root: &Path, folder: impl AsRef<Path>, words: &[impl AsRef<OsStr>]) -> Output {
    let mut command = Command::new("git");
    command.env_clear().envs(environment(root, &[]));
    let command = command.args(words).current_dir(root.join(folder));
    command.output().expect("git")
}

fn git_in(root: &Path, folder: impl AsRef<Path>, words: &[&str]) -> String {
    let output = try_git(root, folder, words);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{words:?}: {errors}");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Whether the sandbox works, so that a test of it can run. In CI it has to.
pub fn has_sandbox(git: &Git) -> bool {
    if !git.has_sandbox() {
        let words = ["--unshare-all", "--ro-bind", "/", "/", "true"];
        let plain = Command::new("bwrap").args(words).output();
        let works = plain.is_ok_and(|output| output.status.success());
        assert!(!works, "bubblewrap works, but not the way we use it");
        let is_ci = std::env::var_os("CI").is_some();
        assert!(!is_ci, "CI has to test the sandbox");
        eprintln!("SKIPPED: this test needs bubblewrap, which doesn't work here");
    }
    git.has_sandbox()
}

/// A command that sees everything, but the Git folder of the agent in place of
/// the one in the work folder.
fn in_sandbox(root: &Path, agent: &AgentGit) -> Command {
    let mut command = Command::new("bwrap");
    command.env_clear().envs(environment(root, &[]));
    command.args(["--dev-bind", "/", "/", "--bind"]);
    command.arg(&agent.git).arg(agent.folder.join(".git"));
    for path in &agent.submodules {
        command
            .arg("--tmpfs")
            .arg(path)
            .arg("--remount-ro")
            .arg(path);
    }
    command.arg("--chdir").arg(&agent.folder);
    command
}

/// Never the settings, keys or login of whoever runs the tests.
pub fn environment(root: &Path, more: &[(&str, &OsStr)]) -> Vec<(OsString, OsString)> {
    let home = root.join("home");
    let settings = home.join("settings");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let basic: [(&str, &OsStr); 9] = [
        ("PATH", &path),
        ("HOME", home.as_os_str()),
        ("XDG_CONFIG_HOME", home.as_os_str()),
        ("GIT_CONFIG_GLOBAL", settings.as_os_str()),
        ("GIT_CONFIG_NOSYSTEM", OsStr::new("1")),
        ("GIT_AUTHOR_NAME", OsStr::new("Alex")),
        ("GIT_AUTHOR_EMAIL", OsStr::new("alex@example.com")),
        ("GIT_COMMITTER_NAME", OsStr::new("Alex")),
        ("GIT_COMMITTER_EMAIL", OsStr::new("alex@example.com")),
    ];
    let mut all = Vec::new();
    for (name, value) in basic.iter().chain(more) {
        all.retain(|(known, _)| known != name);
        all.push((OsString::from(name), value.to_os_string()));
    }
    all
}
