//! What an agent has staged and nobody else has.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::error::GitError;
use super::lost::LostCommit;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::status::paths_in;
use super::work_folder::WorkFolders;

/// The ID of an empty file, for both ways to name objects. Git also uses it for
/// a file that is only announced (`git add --intent-to-add`).
const EMPTY: [&str; 2] = [
    "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391",
    "473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813",
];

/// A version of a file that an agent has staged, but neither committed nor left
/// in the work folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedFile {
    /// Names the content. The user agrees to it like to a commit.
    pub id: Commit,
    pub path: PathBuf,
}

/// What only the Git folder of an agent has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeftBehind {
    pub commits: Vec<LostCommit>,
    pub staged: Vec<StagedFile>,
}

impl LeftBehind {
    pub fn is_empty(&self) -> bool {
        self.commits.is_empty() && self.staged.is_empty()
    }

    pub fn ids(&self) -> impl Iterator<Item = &Commit> {
        let staged = self.staged.iter().map(|file| &file.id);
        self.commits.iter().map(|commit| &commit.id).chain(staged)
    }
}

struct Entry {
    mode: String,
    file: StagedFile,
}

impl WorkFolders {
    /// Compares with the work folder, or with the remote if there is none.
    pub(super) async fn only_staged(
        &self,
        agent: &StandIn<'_>,
        own: Option<&StandIn<'_>>,
    ) -> Result<Vec<StagedFile>, GitError> {
        let answer = agent.ask(&agent.call(["ls-files", "-z", "--stage"])).await;
        let answer = answer.map_err(|error| match error {
            GitError::TooMuchOutput => GitError::TooManyFiles,
            error => error,
        })?;
        let mut entries: Vec<Entry> = answer.split(|byte| *byte == 0).filter_map(entry).collect();
        let ids: String = entries
            .iter()
            .map(|entry| format!("{}\n", entry.file.id))
            .collect();
        let words = ["cat-file", "--batch-check=%(objectname)"];
        let call = own.map_or_else(|| self.store.call(words), |own| own.call(words));
        let call = call.input(agent.list(ids.as_bytes())?);
        let answer = self.store.git.ask(&call).await?;
        let answer = String::from_utf8_lossy(&answer);
        let missing: HashSet<&str> = answer
            .lines()
            .filter_map(|line| line.strip_suffix(" missing"))
            .collect();
        entries.retain(|entry| missing.contains(entry.file.id.as_str()));
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let committed = self.committed(agent).await?;
        entries.retain(|entry| !committed.contains(entry.file.id.as_str()));
        if let (Some(own), false) = (own, entries.is_empty()) {
            let changed = changed(own, &entries).await?;
            entries.retain(|entry| changed.contains(&entry.file.path));
        }
        Ok(entries.into_iter().map(|entry| entry.file).collect())
    }

    /// All that is in the agent's own commits, which are named anyway.
    async fn committed(&self, agent: &StandIn<'_>) -> Result<HashSet<String>, GitError> {
        let words = [
            "rev-list",
            "--objects",
            "--no-object-names",
            "--ignore-missing",
            "--stdin",
            "--all",
            "--reflog",
        ];
        let known = agent.list(self.store.without_known().await?.as_bytes())?;
        let answer = agent.ask(&agent.call(words).long().input(known)).await?;
        let answer = String::from_utf8_lossy(&answer);
        Ok(answer.lines().map(str::to_string).collect())
    }
}

/// Reads `<mode> <id> <stage><tab><path>`. Submodules have no content.
fn entry(line: &[u8]) -> Option<Entry> {
    let tab = line.iter().position(|byte| *byte == b'\t')?;
    let facts = String::from_utf8_lossy(&line[..tab]);
    let mut facts = facts.split(' ');
    let (mode, id) = (facts.next()?.to_string(), Commit::parse(facts.next()?)?);
    let is_file = mode != "160000" && !EMPTY.contains(&id.as_str());
    let path = Path::new(OsStr::from_bytes(&line[tab + 1..])).to_path_buf();
    is_file.then_some(Entry {
        mode,
        file: StagedFile { id, path },
    })
}

/// The files that are not in the work folder with this content.
async fn changed(own: &StandIn<'_>, entries: &[Entry]) -> Result<HashSet<PathBuf>, GitError> {
    let mut list = Vec::new();
    for Entry { mode, file } in entries {
        list.extend(format!("{mode} {}\t", file.id).into_bytes());
        list.extend(file.path.as_os_str().as_bytes());
        list.push(0);
    }
    let index = own.name("staged");
    let call = |words: &[&str]| own.words(words).with("GIT_INDEX_FILE", &index);
    let add = call(&["update-index", "-z", "--index-info"]);
    own.ask(&add.input(own.list(&list)?)).await?;
    // Compares the content, and ends with 1 if some are different.
    own.answer(&call(&["update-index", "-q", "--refresh"]).long())
        .await?;
    let differ = own.ask(&call(&["diff-files", "--name-only", "-z"])).await?;
    let mut changed: HashSet<PathBuf> = paths_in(&differ).collect();
    // Git leaves out paths that it doesn't take, such as one below `.git`.
    let known = own.ask(&call(&["ls-files", "-z"])).await?;
    let known: HashSet<PathBuf> = paths_in(&known).collect();
    let paths = entries.iter().map(|entry| &entry.file.path);
    changed.extend(paths.filter(|path| !known.contains(*path)).cloned());
    Ok(changed)
}
