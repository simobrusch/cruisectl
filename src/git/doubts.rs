//! Files that the user should look at before they get into the branch.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::aside::{is_rescued, original};
use super::blobs::{Blob, Most, read_blobs};
use super::differ::{LINK, NOTHING, SUBMODULE};
use super::error::GitError;
use super::filters::{QUESTION, with_filter};
use super::nested::with_ends;
use super::private::is_private;
use super::refused::{Doubt, Doubtful};
use super::repo::Commit;
use super::rules::ignored_in;
use super::stand_in::StandIn;
use super::status::paths_in;
use super::tree::Files;

const LARGE: u64 = 5 * 1024 * 1024;
const START: usize = 64 * 1024;

/// A file that a commit adds or changes.
struct Changed {
    path: PathBuf,
    kind: String,
    id: String,
    /// The IDs that it had before. Empty for a new file.
    before: Vec<String>,
}

/// What is looked at.
pub(super) struct Look<'a> {
    pub files: &'a Files,
    /// The commits after the first one, up to the second one. Those that the
    /// remote has are fine.
    pub commits: [&'a Commit; 2],
    /// Commits whose rules said until now what Git ignores.
    pub rules: &'a [&'a Commit],
}

impl Look<'_> {
    /// `is_fine` says what nobody has to look at.
    pub async fn doubts(
        &self,
        own: &StandIn<'_>,
        is_fine: impl Fn(&Path, Doubtful) -> bool,
    ) -> Result<Vec<Doubt>, GitError> {
        let mut found: BTreeMap<PathBuf, Doubtful> = BTreeMap::new();
        let files = self.files;
        let mut add = |path: PathBuf, why| {
            if !is_fine(&path, why) {
                found.insert(path, why);
            }
        };
        // The last reason for a file counts, so the most important one is last.
        for (path, size) in files.new.iter().filter(|(_, size)| *size > LARGE) {
            add(path.clone(), Doubtful::Large(*size));
        }
        for path in &files.converted {
            add(path.clone(), Doubtful::Converted);
        }
        let new: Vec<PathBuf> = files.new.iter().map(|(path, _)| path.clone()).collect();
        for path in ignored_in(own, self.rules, &new).await? {
            add(path, Doubtful::Ignored);
        }
        for (path, why) in self.rescued(own, files.taken.iter()).await? {
            add(path, why);
        }
        let [since, tip] = self.commits;
        if tip != since {
            for (path, why) in self.in_commits(own, since, tip).await? {
                add(path, why);
            }
        }
        let known = files.private.iter();
        let known = known.map(|(path, id)| (path.clone(), id.clone())).collect();
        for path in private_since(own, known).await? {
            add(path, Doubtful::Private);
        }
        let found = found.into_iter().map(|(path, why)| Doubt { path, why });
        Ok(found.collect())
    }

    /// Those that are named as a rescued file.
    async fn rescued(
        &self,
        own: &StandIn<'_>,
        paths: impl Iterator<Item = &PathBuf>,
    ) -> Result<Vec<(PathBuf, Doubtful)>, GitError> {
        let paths: Vec<PathBuf> = paths.filter(|path| is_rescued(path)).cloned().collect();
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let before =
            |path: &PathBuf| path.with_file_name(original(path.file_name().unwrap_or_default()));
        let names: Vec<PathBuf> = paths
            .iter()
            .map(before)
            .chain(paths.iter().cloned())
            .collect();
        let question = own.call(QUESTION).with("GIT_INDEX_FILE", &self.files.index);
        let question = question.input(own.list(&with_ends(&names))?).long();
        let filtered = with_filter(&own.ask(&question).await?);
        let filtered: HashSet<PathBuf> = filtered.into_iter().collect();
        let rescued = paths.into_iter().map(|path| {
            let loses_filter = filtered.contains(&before(&path)) && !filtered.contains(&path);
            (path, Doubtful::Rescued { loses_filter })
        });
        Ok(rescued.collect())
    }

    async fn in_commits(
        &self,
        own: &StandIn<'_>,
        since: &Commit,
        tip: &Commit,
    ) -> Result<Vec<(PathBuf, Doubtful)>, GitError> {
        let changed = changed(own, since, tip).await?;
        if changed.is_empty() {
            return Ok(Vec::new());
        }
        let new: Vec<&Changed> = changed
            .iter()
            .filter(|file| file.before.is_empty())
            .collect();
        let mut hidden = ignored(own, &new).await?;
        let paths: HashSet<PathBuf> = new.iter().map(|file| file.path.clone()).collect();
        let paths: Vec<PathBuf> = paths.into_iter().collect();
        hidden.extend(ignored_in(own, self.rules, &paths).await?);
        let looks = look_into(own, &changed).await?;
        let (mut found, mut before) = (Vec::new(), Vec::new());
        let paths = changed.iter().map(|file| &file.path);
        found.extend(self.rescued(own, paths).await?);
        for ((is_private, size), file) in looks.into_iter().zip(changed) {
            if !file.before.is_empty() {
                let ids = file.before.into_iter().filter(|_| is_private);
                before.extend(ids.map(|id| (file.path.clone(), id)));
            } else if is_private {
                found.push((file.path, Doubtful::Private));
            } else if hidden.contains(&file.path) {
                found.push((file.path, Doubtful::Ignored));
            } else if size > LARGE {
                found.push((file.path, Doubtful::Large(size)));
            }
        }
        let private = private_since(own, before).await?;
        found.extend(private.into_iter().map(|path| (path, Doubtful::Private)));
        Ok(found)
    }
}

/// Whether each file looks private, and its size if it wasn't read.
async fn look_into(own: &StandIn<'_>, files: &[Changed]) -> Result<Vec<(bool, u64)>, GitError> {
    let ids = files.iter().map(|file| file.id.clone()).collect();
    let names: Vec<(PathBuf, bool)> = files
        .iter()
        .map(|file| (file.path.clone(), file.kind == LINK))
        .collect();
    let most = Most {
        each: LARGE,
        together: u64::MAX,
    };
    let looks = read_blobs(own, ids, most, move |at, blob| {
        let (path, is_link) = &names[at];
        match blob {
            Blob::NotRead(size) => (is_private(path, b""), size),
            Blob::Whole(_) if *is_link => (is_private(path, b""), 0),
            Blob::Whole(text) => (is_private(path, &text[..text.len().min(START)]), 0),
        }
    });
    looks.await
}

/// Those that didn't look like a key with the ID that they had before.
async fn private_since(
    own: &StandIn<'_>,
    files: Vec<(PathBuf, String)>,
) -> Result<Vec<PathBuf>, GitError> {
    let files = files.into_iter().map(|(path, id)| Changed {
        path,
        id,
        kind: String::new(),
        before: Vec::new(),
    });
    let files: Vec<Changed> = files.collect();
    let looks = look_into(own, &files).await?;
    let new = files.into_iter().zip(looks);
    let new = new.filter(|(_, (was_private, _))| !was_private);
    Ok(new.map(|(file, _)| file.path).collect())
}

async fn changed(
    own: &StandIn<'_>,
    since: &Commit,
    tip: &Commit,
) -> Result<Vec<Changed>, GitError> {
    let words = [
        "log",
        "--stdin",
        "-c",
        "--root",
        "--raw",
        "--no-abbrev",
        "--no-renames",
        "--no-ext-diff",
        "--diff-filter=AMT",
        "--format=",
        "-z",
    ];
    let known = own.without_known().await?;
    let list = own.list(format!("{tip}\n^{since}\n{known}").as_bytes())?;
    let text = own.ask(&own.call(words).long().input(list)).await?;
    let mut found = Vec::new();
    let mut parts = text.split(|byte| *byte == 0);
    while let Some(part) = parts.next() {
        let facts = String::from_utf8_lossy(part);
        let facts = facts.trim_start();
        // With two parents there are two colons, and one more kind and ID.
        let parents = facts.bytes().take_while(|byte| *byte == b':').count();
        if parents == 0 {
            continue;
        }
        let facts: Vec<&str> = facts[parents..].split(' ').collect();
        let (kind, id) = (facts.get(parents), facts.get(2 * parents + 1));
        if let (Some(kind), Some(id), Some(path)) = (kind, id, parts.next())
            && *kind != SUBMODULE
        {
            let before = facts[..parents].iter().zip(&facts[parents + 1..]);
            let before = before.filter(|(kind, _)| ![NOTHING, SUBMODULE].contains(*kind));
            found.push(Changed {
                path: PathBuf::from(OsStr::from_bytes(path)),
                kind: (*kind).to_string(),
                id: (*id).to_string(),
                before: before.map(|(_, id)| (*id).to_string()).collect(),
            });
        }
    }
    Ok(found)
}

/// `git check-ignore` would do as well, but fails for a path below a link.
async fn ignored(own: &StandIn<'_>, files: &[&Changed]) -> Result<HashSet<PathBuf>, GitError> {
    let index = own.name(&uuid::Uuid::new_v4().to_string());
    let lines = files.iter().flat_map(|file| {
        let facts = format!("{} {}\t", file.kind, file.id).into_bytes();
        [&facts, file.path.as_os_str().as_bytes(), b"\0"].concat()
    });
    let list = own.list(&lines.collect::<Vec<u8>>())?;
    let words = ["update-index", "--replace", "-z", "--index-info"];
    let call = own.call(words).input(list).with("GIT_INDEX_FILE", &index);
    own.ask(&call.long()).await?;
    let words = [
        "ls-files",
        "-z",
        "--cached",
        "--ignored",
        "--exclude-standard",
    ];
    let call = own.call(words).with("GIT_INDEX_FILE", &index);
    let list = own.ask(&call.long()).await?;
    Ok(paths_in(&list).collect())
}
