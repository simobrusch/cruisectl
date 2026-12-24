//! Compares files of a work folder with what Git has, byte for byte.
//!
//! Git takes a file as unchanged if it would save the same, although the file
//! can have other bytes. Before one is replaced, that isn't good enough: it has
//! to be exactly what Git has, or what Git writes for that.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use uuid::Uuid;

use super::blobs::{ALL, Blob, read_blobs};
use super::converted::says_the_same;
use super::differ::LINK;
use super::error::GitError;
use super::files::on_disk;
use super::nested::with_ends;
use super::program::failure;
use super::stand_in::StandIn;
use super::status::paths_in;
use super::walk::{Place, Stamp};
use super::work_folder::WorkFolder;

/// Writes these files of an index into another folder, as a checkout would.
pub(super) async fn check_out(
    own: &StandIn<'_>,
    index: &Path,
    paths: &[PathBuf],
    to: &Path,
) -> Result<(), GitError> {
    let folder = to.to_path_buf();
    on_disk(move || fs::create_dir_all(&folder).map_err(|error| GitError::file(&folder, &error)))
        .await?;
    if paths.is_empty() {
        return Ok(());
    }
    let call = own.call(["checkout-index", "-z", "--stdin"]).long();
    let call = call.with("GIT_INDEX_FILE", index).with("GIT_WORK_TREE", to);
    own.ask(&call.input(own.list(&with_ends(paths))?))
        .await
        .map(drop)
}

/// A file as Git has it.
#[derive(Clone, Debug)]
pub(super) struct Saved {
    pub path: PathBuf,
    pub kind: String,
    pub id: String,
}

/// How much a file has to be like what Git has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Same {
    /// Byte for byte.
    Bytes,
    /// A text can have other ends of lines, since Git saved it without a
    /// question. We only guess what is a text, so keep the bytes all the same.
    Text,
}

/// What a look at some files has found.
pub(super) struct Looked {
    /// `None` for those that are not like what Git has.
    pub stamps: HashMap<PathBuf, Option<Stamp>>,
    /// Those that are like it only by [`Same::Text`].
    pub unlike: Vec<PathBuf>,
}

/// Looks whether these files are what Git has. Those that aren't get no stamp.
///
/// `index` has all of them, and `aside` is an empty folder to write to. Files
/// in `raw` have to be like in Git without any conversion.
pub(super) async fn stamps(
    own: &StandIn<'_>,
    folder: &WorkFolder,
    index: &Path,
    files: Vec<Saved>,
    raw: &HashSet<PathBuf>,
    aside: &Path,
    same: Same,
) -> Result<Looked, GitError> {
    let written = files.iter().filter(|file| !raw.contains(&file.path));
    let written: Vec<PathBuf> = written.map(|file| file.path.clone()).collect();
    check_out(own, index, &written, aside).await?;
    let (root, aside) = (folder.path.clone(), aside.to_path_buf());
    let looked = on_disk(move || {
        let failed = |error: io::Error| GitError::file(&root, &error);
        let here = Place::open(&root).map_err(failed)?;
        let aside = Place::open(&aside).map_err(failed)?;
        let looked = files.into_iter().map(|file| {
            // Before it is read, so that a later change shows.
            let stamp = here.stamp(&file.path).ok();
            let stamp = stamp.filter(|stamp| stamp.kind() == file.kind);
            let is_same = stamp.is_some() && is_as_written(&here, &aside, &file.path);
            (file, stamp, is_same)
        });
        Ok(looked.collect::<Vec<_>>())
    })
    .await?;
    let (open, done): (Vec<_>, Vec<_>) = looked
        .into_iter()
        .partition(|(_, stamp, is_same)| stamp.is_some() && !is_same);
    let done = done.into_iter().map(|(file, stamp, _)| (file.path, stamp));
    let mut stamps: HashMap<PathBuf, Option<Stamp>> = done.collect();
    let ids = open.iter().map(|(file, ..)| file.id.clone()).collect();
    let root = folder.path.clone();
    let found = read_blobs(own, ids, ALL, move |at, blob| {
        let (file, stamp, _) = &open[at];
        let same = if file.kind == LINK { Same::Bytes } else { same };
        let how = is_as_saved(&root, &file.path, &blob, same).unwrap_or(None);
        (file.path.clone(), stamp.filter(|_| how.is_some()), how)
    });
    let found = found.await?;
    let unlike = found.iter().filter(|(_, _, how)| *how == Some(Same::Text));
    let unlike = unlike.map(|(path, ..)| path.clone()).collect();
    stamps.extend(found.into_iter().map(|(path, stamp, _)| (path, stamp)));
    Ok(Looked { stamps, unlike })
}

/// Whether a file has the bytes that Git has written for it.
pub(super) fn is_as_written(here: &Place, aside: &Place, path: &Path) -> bool {
    let one = aside.content(path);
    let is_same = one.and_then(|one| is_same(one, here.content(path)?));
    is_same.unwrap_or(false)
}

/// How a file is the same as in Git, if it is.
fn is_as_saved(root: &Path, path: &Path, blob: &Blob, same: Same) -> io::Result<Option<Same>> {
    let Blob::Whole(saved) = blob else {
        return Ok(None);
    };
    let mut content = Place::open(root)?.content(path)?;
    if same == Same::Bytes {
        return Ok(is_same(saved.as_slice(), content)?.then_some(Same::Bytes));
    }
    let mut text = Vec::new();
    content.read_to_end(&mut text)?;
    if text == *saved {
        return Ok(Some(Same::Bytes));
    }
    Ok(says_the_same(&text, saved).then_some(Same::Text))
}

/// Those of these files that Git would save differently than in this index. For
/// the others, Git has nothing to save, whatever is in them.
pub(super) async fn changed_since(
    own: &StandIn<'_>,
    index: &Path,
    paths: &[PathBuf],
) -> Result<Vec<PathBuf>, GitError> {
    let (from, copy) = (index.to_path_buf(), own.name(&Uuid::new_v4().to_string()));
    let to = copy.clone();
    on_disk(move || {
        let copied = fs::copy(&from, &to);
        copied.map_err(|error| GitError::file(&from, &error))
    })
    .await?;
    // Those that are as in the commit byte for byte were marked.
    let words = ["update-index", "--no-assume-unchanged", "-z", "--stdin"];
    let call = own.call(words).with("GIT_INDEX_FILE", &copy);
    own.ask(&call.input(own.list(&with_ends(paths))?)).await?;
    let call = own.call(["update-index", "-q", "--refresh"]).long();
    let answer = own.answer(&call.with("GIT_INDEX_FILE", &copy)).await?;
    // Ends with 1 if some differ.
    if !matches!(answer.code, Some(0 | 1)) {
        return Err(failure(&answer));
    }
    let words = ["diff-files", "-z", "--name-only", "--ignore-submodules=all"];
    let call = own.call(words).long().with("GIT_INDEX_FILE", &copy);
    let changed: HashSet<PathBuf> = paths_in(&own.ask(&call).await?).collect();
    let changed = paths.iter().filter(|path| changed.contains(*path));
    Ok(changed.cloned().collect())
}

fn is_same(one: impl Read, other: impl Read) -> io::Result<bool> {
    let (mut one, mut other) = (BufReader::new(one), BufReader::new(other));
    loop {
        let (a, b) = (one.fill_buf()?, other.fill_buf()?);
        let most = a.len().min(b.len());
        if most == 0 {
            return Ok(a.len() == b.len());
        }
        if a[..most] != b[..most] {
            return Ok(false);
        }
        one.consume(most);
        other.consume(most);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_bytes_are_the_same() {
        let same = |one: &[u8], other: &[u8]| is_same(one, other).expect("read");
        let long = vec![7; 20_000];
        assert!(same(b"", b"") && same(&long, &long));
        assert!(!same(&long, &long[1..]) && !same(b"", b"a") && !same(b"ab", b"ac"));
        // In pieces of another size.
        let pieces = long[..5].chain(&long[5..9_000]).chain(&long[9_000..]);
        assert!(is_same(pieces, long.as_slice()).expect("read"));
    }
}
