//! What is at the remote of a linked repo, in a bare repo of ours.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::blobs::next;
use super::call::{Call, Settings};
use super::differ::{LINK, SUBMODULE};
use super::error::GitError;
use super::files::{on_disk, private_folder};
use super::layout::{Layout, core, quoted};
use super::lock::Lock;
use super::program::Git;
use super::repo::{Commit, Repo, RepoName, RepoSettings, shared_folder};
use super::scratch::{Scratch, Temp};
use super::stand_in::input;
use crate::files::replace;

/// Where the branches of the user are named while the store is built.
const KNOWN: &str = "refs/known/";

/// Has the branches and tags that the remote had at the last fetch, with all
/// their commits. Its branches are only those of the remote. It needs nothing
/// outside of its folder, and nothing in it is ever deleted: the work folders
/// need it.
#[derive(Clone, Debug)]
pub struct Store {
    pub(super) git: Git,
    pub(super) repo: Arc<Repo>,
    pub(super) scratch: Arc<Scratch>,
    /// How objects are named, for the settings of other repos of ours.
    pub(super) format: &'static str,
    /// The data folder of the profile.
    pub(super) data: PathBuf,
    path: PathBuf,
}

/// A file in a commit, as Git lists it.
struct Listed {
    mode: String,
    id: String,
    path: String,
}

impl Repo {
    /// Reads where the folder of the user pushes to, and asks there which branch is
    /// the default one.
    pub async fn find(
        git: &Git,
        data_dir: &Path,
        name: RepoName,
        path: PathBuf,
    ) -> Result<Self, GitError> {
        let address = git.address(&path).await?;
        let mut repo = Self {
            name,
            path,
            address: address.ok_or(GitError::Address("it has no remote origin"))?,
            // Any name will do for the question.
            default_branch: "main".to_string(),
        };
        let mut store = Store::place(git.clone(), data_dir, &repo).await?;
        let user = shared_folder(&repo.path).await?;
        store.format = RepoSettings::read(git, &user).await?.format();
        let empty = Arc::new(store.scratch.folder()?);
        let start = store.start(&empty, None, &[])?;
        let remote = start.ask_remote(&repo.default_branch).await?;
        repo.default_branch = remote.default_branch.ok_or(GitError::NoDefaultBranch)?;
        Ok(repo)
    }
}

impl Store {
    /// The store of a repo that was linked with this address before.
    ///
    /// Agents must not be able to write to `data_dir`, only to the work folder
    /// that they were started in.
    pub async fn open(git: Git, data_dir: &Path, repo: &Repo) -> Result<Self, GitError> {
        let mut store = Self::place(git, data_dir, repo).await?;
        let settings = store.settings().await?;
        let settings = settings.filter(|settings| settings.has_address(repo));
        let settings = settings.ok_or_else(|| store.not_linked())?;
        store.format = settings.format();
        Ok(store)
    }

    /// Creates the store, or uses the one that is there, and fetches what the
    /// remote has. Objects that the user's repo has are copied from there, so
    /// that less has to be loaded. It can take minutes.
    pub async fn link(git: Git, data_dir: &Path, repo: &Repo) -> Result<Self, GitError> {
        let mut store = Self::place(git, data_dir, repo).await?;
        let user = shared_folder(&repo.path).await?;
        let lock = store.lock().await?;
        let Some(old) = store.settings().await? else {
            store.format = RepoSettings::read(&store.git, &user).await?.format();
            store.build(&user).await?;
            return Ok(store);
        };
        store.format = old.format();
        let config = store.path.join("config");
        let before = fs::read_to_string(&config);
        let before = before.map_err(|error| GitError::file(&config, &error))?;
        let write = |text: &str| {
            let written = replace(&config, text);
            written.map_err(|error| GitError::file(&config, &error))
        };
        write(&store.config())?;
        if let Err(error) = store.fetch_and_compare(&lock, store.git.times.long).await {
            write(&before)?;
            return Err(error);
        }
        Ok(store)
    }

    /// Takes over what changed at the remote. Every work folder sees the new
    /// commits right away.
    pub async fn fetch(&self) -> Result<(), GitError> {
        let lock = self.lock().await?;
        self.fetch_and_compare(&lock, self.git.times.remote).await
    }

    pub fn repo(&self) -> &Repo {
        &self.repo
    }

    /// The same store, used with this Git.
    pub(crate) fn with_git(self, git: Git) -> Self {
        Self { git, ..self }
    }

    /// As [`Git::has_sandbox`].
    pub fn has_sandbox(&self) -> bool {
        self.git.has_sandbox()
    }

    /// The newest commit of a branch at the last fetch.
    pub async fn tip(&self, branch: &str) -> Result<Option<Commit>, GitError> {
        let name = format!("refs/heads/{branch}");
        let format = "--format=%(objectname) %(refname)";
        let answer = self.call(["for-each-ref", format, &name]);
        let answer = self.git.ask(&answer).await?;
        let answer = String::from_utf8_lossy(&answer);
        // Without a branch of this name, those in a folder of this name match.
        let mut lines = answer.lines().filter_map(|line| line.split_once(' '));
        let line = lines.find(|(_, known)| *known == name);
        Ok(line.and_then(|(commit, _)| Commit::parse(commit)))
    }

    /// The names of all files in a commit of the remote, without submodules. One that is no
    /// UTF-8 has other characters in it, so [`Store::file_at`] doesn't find that file.
    pub async fn paths_at(&self, commit: &Commit) -> Result<Vec<String>, GitError> {
        let files = self.tree_at(commit).await?.into_iter();
        let files = files.filter(|file| file.mode != SUBMODULE);
        Ok(files.map(|file| file.path).collect())
    }

    /// All links in a commit of the remote, each with the path that it leads to.
    pub async fn links_at(&self, commit: &Commit) -> Result<Vec<(String, String)>, GitError> {
        let files = self.tree_at(commit).await?.into_iter();
        let links: Vec<Listed> = files.filter(|file| file.mode == LINK).collect();
        if links.is_empty() {
            return Ok(Vec::new());
        }
        let ids: String = links.iter().flat_map(|link| [&link.id, "\n"]).collect();
        let call = self.call(["cat-file", "--batch"]).long();
        let texts = self.ask_with(call, ids.as_bytes()).await?;
        let mut texts = &texts[..];
        let read = |link: Listed| {
            let to = next(&mut texts, &self.path)?;
            Ok((link.path, String::from_utf8_lossy(&to).into_owned()))
        };
        links.into_iter().map(read).collect()
    }

    /// All that a commit of the remote has, but no folders.
    async fn tree_at(&self, commit: &Commit) -> Result<Vec<Listed>, GitError> {
        let words = ["ls-tree", "-r", "-z", "--full-tree", commit.as_str()];
        let files = self.git.ask(&self.call(words).long()).await?;
        let files = files
            .split(|byte| *byte == 0)
            .filter(|file| !file.is_empty());
        let read = |file: &[u8]| {
            let file = String::from_utf8_lossy(file);
            let (facts, path) = file.split_once('\t')?;
            let mut facts = facts.split(' ');
            Some(Listed {
                mode: facts.next()?.into(),
                id: facts.nth(1)?.into(),
                path: path.into(),
            })
        };
        let unknown = || GitError::Failed("the files of a commit can't be read".to_string());
        files.map(|file| read(file).ok_or_else(unknown)).collect()
    }

    /// All branches and tags, each line with a commit and a name. The names are
    /// as the remote has them. As text, two of them could be the same.
    pub(super) async fn refs(&self) -> Result<Vec<u8>, GitError> {
        let format = "--format=%(objectname) %(refname)";
        let call = self.call(["for-each-ref", format, "refs/heads", "refs/tags"]);
        self.git.ask(&call).await
    }

    /// Lines for Git that leave out everything the remote has.
    pub(super) async fn without_known(&self) -> Result<String, GitError> {
        let refs = self.refs().await?;
        let refs = String::from_utf8_lossy(&refs);
        let commits = refs.lines().filter_map(|line| line.split_once(' '));
        Ok(commits.map(|(commit, _)| format!("^{commit}\n")).collect())
    }

    /// Whether the remote had this commit at the last fetch, in any branch.
    pub(super) async fn contains(&self, commit: &Commit) -> Result<bool, GitError> {
        let exists = format!("{commit}^{{commit}}");
        let call = self.call(["cat-file", "-e", &exists]);
        if self.git.answer(&call).await?.code != Some(0) {
            return Ok(false);
        }
        let known = format!("{commit}\n{}", self.without_known().await?);
        let call = self.call(["rev-list", "--max-count=1", "--stdin"]);
        Ok(self.ask_with(call, known.as_bytes()).await?.is_empty())
    }

    /// With this input.
    pub(super) async fn ask_with(&self, call: Call, list: &[u8]) -> Result<Vec<u8>, GitError> {
        let temp = Arc::new(self.scratch.folder()?);
        let call = call.input(input(&temp.path, list)?);
        self.git.ask(&call.keep(&temp)).await
    }

    pub(super) fn call<const N: usize>(&self, words: [&str; N]) -> Call {
        Call::new(Settings::Ours, words).with("GIT_DIR", &self.path)
    }

    pub(super) fn objects(&self) -> PathBuf {
        self.path.join("objects")
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    async fn place(git: Git, data_dir: &Path, repo: &Repo) -> Result<Self, GitError> {
        let data = private_folder(data_dir)?;
        let stores = private_folder(&data.join("git/stores"))?;
        Ok(Self {
            git,
            repo: Arc::new(repo.clone()),
            scratch: Scratch::open(&data.join("git/scratch")).await?,
            format: "",
            path: stores.join(repo.name.as_str()),
            data,
        })
    }

    async fn settings(&self) -> Result<Option<RepoSettings>, GitError> {
        if !self.path.exists() {
            return Ok(None);
        }
        RepoSettings::read(&self.git, &self.path).await.map(Some)
    }

    fn not_linked(&self) -> GitError {
        GitError::NotLinked(self.repo.name.as_str().to_string())
    }

    pub(super) async fn lock(&self) -> Result<Arc<Lock>, GitError> {
        private_folder(self.path.parent().unwrap_or(&self.data))?;
        // A first fetch can take as long as that.
        let lock = Lock::wait(self.beside(".lock"), self.git.times.long).await;
        lock.map_err(|error| match error {
            GitError::AlreadyWorking => GitError::StoreBusy,
            error => error,
        })
    }

    pub(super) fn beside(&self, end: &str) -> PathBuf {
        let mut file = self.path.clone().into_os_string();
        file.push(end);
        PathBuf::from(file)
    }

    fn config(&self) -> String {
        // Conditions in the user's settings can ask for this address.
        let address = quoted(self.repo.address.as_str());
        let core = core(true, self.format);
        format!("{core}[remote \"origin\"]\n\turl = {address}\n")
    }

    /// Fills a temporary folder, which then becomes the store.
    async fn build(&self, user: &Path) -> Result<(), GitError> {
        // Tells early if there is no way to the remote.
        let empty = Arc::new(self.scratch.folder()?);
        let start = self.start(&empty, None, &[])?;
        start.ask_remote(&self.repo.default_branch).await?;
        let built = match self.build_from(user).await {
            Ok(built) => built,
            Err(error) => {
                tracing::warn!("the user's repo is no help, so all is loaded: {error}");
                let temp = Arc::new(self.scratch.folder()?);
                let start = self.start(&temp, None, &[])?;
                start.fetch_all(&temp, self.git.times.long).await?;
                temp
            }
        };
        let path = self.path.clone();
        on_disk(move || {
            let moved = fs::rename(&built.path, &path);
            moved.map_err(|error| GitError::file(&path, &error))
        })
        .await
    }

    /// Takes the objects from the user's repo and only the rest from the
    /// remote.
    async fn build_from(&self, user: &Path) -> Result<Arc<Temp>, GitError> {
        let settings = RepoSettings::read(&self.git, user).await?;
        if settings.is_partial() || user.join("shallow").exists() {
            return Err(GitError::Failed("it has no whole history".to_string()));
        }
        let words = ["for-each-ref", "--format=%(objecttype) %(objectname)"];
        let call = Call::new(Settings::Ours, words).with("GIT_DIR", user);
        let known = self.git.ask(&call).await?;
        let known = String::from_utf8_lossy(&known);
        let known = known
            .lines()
            .filter_map(|line| line.strip_prefix("commit "));
        let known: Vec<&str> = known.collect();
        let refs = known.iter().enumerate();
        let refs: String = refs.map(|(at, id)| format!("{id} {KNOWN}{at}\n")).collect();
        let temp = Arc::new(self.scratch.folder()?);
        let objects = user.join("objects");
        let new = self.start(&temp, Some(&objects), refs.as_bytes())?;
        new.fetch_all(&temp, self.git.times.long).await?;
        let all = (0..known.len()).map(|at| format!("delete {KNOWN}{at}\n"));
        let all = input(&temp.path, all.collect::<String>().as_bytes())?;
        let call = new.call(["update-ref", "--no-deref", "--stdin"]);
        self.git.ask(&call.input(all).keep(&temp)).await?;
        // Copies everything that is only borrowed so far.
        let call = new.call(["repack", "-a", "-d", "-q"]).long().keep(&temp);
        self.git.ask(&call).await?;
        let borrowed = temp.path.join("objects/info/alternates");
        fs::remove_file(&borrowed).map_err(|error| GitError::file(&borrowed, &error))?;
        let call = new.call(["rev-list", "--objects", "--all", "--quiet"]);
        self.git.ask(&call.long().keep(&temp)).await?;
        Ok(temp)
    }

    /// An empty store in a temporary folder.
    fn start(
        &self,
        temp: &Temp,
        borrows_from: Option<&Path>,
        refs: &[u8],
    ) -> Result<Self, GitError> {
        let layout = Layout {
            config: self.config(),
            head: &self.repo.default_branch,
            borrows_from,
            refs,
        };
        let written = layout.write(&temp.path);
        written.map_err(|error| GitError::file(&temp.path, &error))?;
        Ok(Self {
            path: temp.path.clone(),
            ..self.clone()
        })
    }
}
