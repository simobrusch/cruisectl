//! Files that Git doesn't save as they are.
//!
//! Attributes come with the files, also from a list that no commit has. With
//! them, Git can drop a part of a line, and then the tests ran with something
//! else than what is in the commit.

use std::io::Read;
use std::path::PathBuf;

use super::blobs::{ALL, Blob, read_blobs};
use super::differ::LINK;
use super::error::GitError;
use super::fresh::Fresh;
use super::stand_in::StandIn;
use super::walk::Place;
use super::work_folder::WorkFolder;

/// Those of `paths` that differ from what is in the index for more than the
/// ends of lines, or for these in a file that is no text.
pub(super) async fn converted(
    own: &StandIn<'_>,
    folder: &WorkFolder,
    index: &Fresh<'_>,
    paths: &[PathBuf],
) -> Result<Vec<PathBuf>, GitError> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let saved = index.known().await?;
    let files = paths.iter().filter_map(|path| {
        let (kind, id) = saved.get(path).filter(|(kind, _)| kind != LINK)?;
        Some((path.clone(), id.clone(), kind))
    });
    let (files, ids): (Vec<PathBuf>, Vec<String>) = files.map(|(path, id, _)| (path, id)).unzip();
    let raw = index.raw_ids(folder, &files).await?;
    let other = files.into_iter().zip(ids).zip(raw);
    let other = other.filter(|((_, id), raw)| id != raw);
    let (files, ids): (Vec<PathBuf>, Vec<String>) = other.map(|(file, _)| file).unzip();
    let root = folder.path.clone();
    let found = read_blobs(own, ids, ALL, move |at, blob| {
        let path = &files[at];
        let mut text = Vec::new();
        let read = Place::open(&root).and_then(|place| place.content(path));
        let read = read.and_then(|mut file| file.read_to_end(&mut text));
        let is_same = matches!(blob, Blob::Whole(saved) if says_the_same(&text, &saved));
        (read.is_err() || !is_same).then(|| path.clone())
    });
    Ok(found.await?.into_iter().flatten().collect())
}

/// Whether two texts differ at most in the ends of their lines. With a zero in
/// it, a file is no text for us, whatever its attributes say.
pub(super) fn says_the_same(one: &[u8], other: &[u8]) -> bool {
    let is_text = |text: &[u8]| !text.contains(&0);
    is_text(one) && is_text(other) && without_returns(one).eq(without_returns(other))
}

/// The bytes without each `\r` that is right before a `\n`.
fn without_returns(text: &[u8]) -> impl Iterator<Item = &u8> {
    let bytes = text.iter().enumerate();
    let kept = bytes.filter(|(at, byte)| **byte != b'\r' || text.get(at + 1) != Some(&b'\n'));
    kept.map(|(_, byte)| byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ends_of_lines_may_differ_and_only_in_text() {
        assert!(says_the_same(b"a\r\nb\r\n", b"a\nb\n"));
        assert!(!says_the_same(b"a\rb\n", b"ab\n"));
        assert!(!says_the_same(b"$Id: x $\n", b"$Id$\n"));
        assert!(!says_the_same(b"\0\r\n", b"\0\n"));
        let late = "x".repeat(9000) + "\0";
        let returns = format!("a\r\n{late}");
        assert!(!says_the_same(
            returns.as_bytes(),
            format!("a\n{late}").as_bytes()
        ));
    }
}
