//! Finds files that belong to a filter, such as Git LFS.
//!
//! A filter is a program, so none runs here. Its files are then as they are in
//! the repo, and changes of them would be saved in the wrong form.

use std::ffi::OsStr;
use std::io::BufRead;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use super::call::Call;
use super::error::GitError;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::status::lines;

/// Asks for the files that the input names, with the attributes in the index.
pub(super) const QUESTION: [&str; 5] = ["check-attr", "--cached", "-z", "--stdin", "filter"];

const NONE: [&[u8]; 3] = [b"unspecified", b"unset", b"set"];

/// Whether an answer names a file with a filter.
pub(super) fn has_filter(answer: impl BufRead) -> Result<bool, GitError> {
    for name in lines(answer).skip(2).step_by(3) {
        if !NONE.contains(&&name?[..]) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Reads the answer: a path, `filter` and its name for each file.
pub(super) fn with_filter(answer: &[u8]) -> Vec<PathBuf> {
    let parts: Vec<&[u8]> = answer.split(|byte| *byte == 0).collect();
    let (files, _) = parts.as_chunks();
    let files = files.iter().filter(|[_, _, name]| !NONE.contains(name));
    files
        .map(|[path, _, _]| PathBuf::from(OsStr::from_bytes(path)))
        .collect()
}

/// Fails if a commit that isn't `known` has a new version of a file with a
/// filter.
pub(super) async fn check_filters(
    own: &StandIn<'_>,
    commit: &Commit,
    known: &str,
) -> Result<(), GitError> {
    // Only what a merge has changed itself, and nothing that was deleted.
    let words = [
        "log",
        "--stdin",
        "-c",
        "--root",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--diff-filter=d",
        "--name-only",
        "--format=",
        "-z",
    ];
    let new = format!("{commit}\n{known}");
    let call = own.call(words).long().input(own.list(new.as_bytes())?);
    let files = own.ask(&call).await?;
    for version in versions(own, commit, &new).await? {
        let index = own.name("version");
        let call = own.call(["read-tree", &version]);
        own.ask(&call.with("GIT_INDEX_FILE", &index)).await?;
        let question = own.call(QUESTION).with("GIT_INDEX_FILE", &index);
        let answer = own.ask(&question.input(own.list(&files)?)).await?;
        if let Some(file) = with_filter(&answer).into_iter().next() {
            return Err(GitError::NeedsFilter(file));
        }
    }
    Ok(())
}

/// The commits whose attributes count: the newest one, and those on both sides
/// of a change of the attributes.
async fn versions(own: &StandIn<'_>, commit: &Commit, new: &str) -> Result<Vec<String>, GitError> {
    let words = ["log", "--stdin", "--full-history", "--format=%H %P"];
    let paths = ["--", ".gitattributes", "**/.gitattributes"];
    let call = paths.iter().fold(own.call(words), Call::path);
    let call = call.with("GIT_GLOB_PATHSPECS", "1");
    let answer = own.ask(&call.input(own.list(new.as_bytes())?)).await?;
    let answer = String::from_utf8_lossy(&answer);
    let mut versions = vec![commit.to_string()];
    versions.extend(answer.split_whitespace().map(str::to_string));
    versions.sort();
    versions.dedup();
    Ok(versions)
}
