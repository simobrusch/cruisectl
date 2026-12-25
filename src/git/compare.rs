//! What a story has changed, file by file, and files as they are on main.

use std::path::{Component, Path, PathBuf};

use super::blobs::{Blob, Most, one_line, read_blobs};
use super::differ::{Change, LINK, SUBMODULE, differ};
use super::error::GitError;
use super::program::failure;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::store::Store;
use super::work_folder::{WorkFolder, WorkFolders};

const MB: u64 = 1024 * 1024;
/// How much is read. The files after that are named all the same.
const MOST: Most = Most {
    each: MB,
    together: 64 * MB,
};
const MOST_FILES: usize = 2_000;

/// One file that was changed. If it was renamed, the two paths are different.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePair {
    /// `None` if it is new.
    pub was: Option<FileSide>,
    /// `None` if it was deleted.
    pub now: Option<FileSide>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSide {
    pub path: PathBuf,
    pub kind: FileKind,
    /// Git's ID of the content.
    pub id: String,
    pub text: Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Plain,
    /// A file that may be run.
    Program,
    /// Its text is where it leads to.
    Link,
    /// Its ID is that of a commit in another repo.
    Submodule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Whole(String),
    /// It has a zero in it, or isn't UTF-8.
    NotText,
    /// It has more than 1 MB, comes after the first 2,000 files or the first 64
    /// MB, or is a submodule.
    NotRead,
}

impl WorkFolders {
    /// What `head` has changed since the branch and `base` parted. `base` is the
    /// newest commit of main, so that what came from there doesn't count.
    ///
    /// Only looks at commits, so an agent may be running.
    pub async fn changes(
        &self,
        folder: &WorkFolder,
        base: &Commit,
        head: &Commit,
    ) -> Result<Vec<FilePair>, GitError> {
        self.check(folder).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        for commit in [base, head] {
            let name = format!("{commit}^{{commit}}");
            let call = own.call(["cat-file", "-e", &name]);
            if own.answer(&call).await?.code != Some(0) {
                return Err(GitError::NoCommit(commit.to_string()));
            }
        }
        let start = parted(&own, base, head).await?;
        let nothing = || GitError::Failed("the branch has nothing in common with main".to_string());
        let start = start.ok_or_else(nothing)?;
        let changes = differ(&own, start.as_str(), head.as_str(), &["-M", "-l1000"]).await?;
        let wanted = changes.iter().take(MOST_FILES).flat_map(sides).flatten();
        let ids = wanted.map(|side| side.id).collect();
        let texts = read_blobs(&own, ids, MOST, |_, blob| text_of(blob)).await?;
        let mut texts = texts.into_iter();
        let pairs = changes.iter().map(|change| {
            // In the same order as above.
            let mut filled = |side: Option<FileSide>| {
                let side = side?;
                let text = texts.next().unwrap_or(Text::NotRead);
                Some(FileSide { text, ..side })
            };
            let [was, now] = sides(change);
            let was = filled(was);
            FilePair {
                was,
                now: filled(now),
            }
        });
        Ok(pairs.collect())
    }
}

/// The commit where these two have parted, if they have one in common.
pub(super) async fn parted(
    own: &StandIn<'_>,
    one: &Commit,
    other: &Commit,
) -> Result<Option<Commit>, GitError> {
    let call = own.call(["merge-base", one.as_str(), other.as_str()]);
    let answer = own.answer(&call).await?;
    match answer.code {
        Some(0) => Ok(Commit::parse(&one_line(&answer.text))),
        Some(1) => Ok(None),
        _ => Err(failure(&answer)),
    }
}

/// Before and after, still without their text.
fn sides(change: &Change) -> [Option<FileSide>; 2] {
    let side = |path: &PathBuf, kind: &str, id: &str| FileSide {
        path: path.clone(),
        kind: match kind {
            "100755" => FileKind::Program,
            LINK => FileKind::Link,
            SUBMODULE => FileKind::Submodule,
            _ => FileKind::Plain,
        },
        id: id.to_string(),
        text: Text::NotRead,
    };
    let old = change.old_path.as_ref().unwrap_or(&change.path);
    let was = change
        .was_there()
        .then(|| side(old, &change.old_kind, &change.old_id));
    let now = change
        .is_there()
        .then(|| side(&change.path, &change.kind, &change.id));
    [was, now]
}

fn text_of(blob: Blob) -> Text {
    match blob {
        Blob::NotRead(_) => Text::NotRead,
        Blob::Whole(bytes) if bytes.contains(&0) => Text::NotText,
        Blob::Whole(bytes) => String::from_utf8(bytes).map_or(Text::NotText, Text::Whole),
    }
}

impl Store {
    /// A file as it is in a commit of the remote, which no agent can change.
    /// `None` if there is none. A link is followed if it stays in the repo. Of
    /// more than 1 MB, or with a zero in it, it is a [`GitError::File`]. What isn't
    /// UTF-8 has other characters in its place: a tool may read it all the same.
    pub async fn file_at(&self, commit: &Commit, path: &str) -> Result<Option<String>, GitError> {
        let exists = format!("{commit}^{{commit}}");
        let call = self.call(["cat-file", "-e", &exists]);
        if self.git.answer(&call).await?.code != Some(0) {
            return Err(GitError::NoCommit(commit.to_string()));
        }
        if !is_plain(path) {
            return Ok(None);
        }
        let format = "--batch-check=%(objecttype) %(objectsize) %(objectname)";
        let call = self.call(["cat-file", format, "--follow-symlinks"]);
        let question = format!("{commit}:{path}\n");
        let answer = self.ask_with(call, question.as_bytes()).await?;
        let answer = String::from_utf8_lossy(&answer);
        let mut facts = answer.lines().next().unwrap_or_default().split(' ');
        if facts.next() != Some("blob") {
            return Ok(None);
        }
        let size: Option<u64> = facts.next().and_then(|size| size.parse().ok());
        let (Some(size), Some(id)) = (size, facts.next()) else {
            return Ok(None);
        };
        let wrong = |why: &str| GitError::File {
            path: path.into(),
            why: why.to_string(),
        };
        if size > MB {
            return Err(wrong("it has more than 1 MB"));
        }
        let text = self.git.ask(&self.call(["cat-file", "blob", id])).await?;
        if text.contains(&0) {
            return Err(wrong("it is no text"));
        }
        Ok(Some(String::from_utf8_lossy(&text).into_owned()))
    }
}

/// Git reads one question per line, and only knows paths from the top.
fn is_plain(path: &str) -> bool {
    let mut parts = Path::new(path).components();
    !path.is_empty()
        && !path.contains('\n')
        && parts.all(|part| matches!(part, Component::Normal(_)))
}
