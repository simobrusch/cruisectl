//! Which files Git was told to ignore before someone changed the rules.
//!
//! Only the `.gitignore` files in the work folder count for Git, and an agent
//! can write to those. Without a line in one of them, a file that was only for
//! the user would be a new file like any other.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::error::GitError;
use super::forms::check_out;
use super::nested::with_ends;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::status::paths_in;

const RULES: &str = ".gitignore";

/// Those of `paths` that the rules in one of these commits ignore. The lists of
/// the user count each time too, unless a rule takes a file out of them.
pub(super) async fn ignored_in(
    own: &StandIn<'_>,
    commits: &[&Commit],
    paths: &[PathBuf],
) -> Result<HashSet<PathBuf>, GitError> {
    let mut found = HashSet::new();
    if paths.is_empty() {
        return Ok(found);
    }
    let files = own.name(&uuid::Uuid::new_v4().to_string());
    // Only names count here, so nobody needs the content.
    let length = commits.first().map_or(40, |commit| commit.as_str().len());
    let kind = format!("100644 {}\t", "1".repeat(length));
    let lines = paths.iter().flat_map(|path| {
        let path = with_ends(std::slice::from_ref(path));
        [kind.as_bytes(), &path].concat()
    });
    let words = ["update-index", "-z", "--index-info"];
    let call = own
        .call(words)
        .input(own.list(&lines.collect::<Vec<u8>>())?);
    own.ask(&call.with("GIT_INDEX_FILE", &files).long()).await?;
    let commits: HashSet<&Commit> = commits.iter().copied().collect();
    for commit in commits {
        let folder = own.name(&uuid::Uuid::new_v4().to_string());
        write_rules(own, commit, &folder).await?;
        let words = [
            "ls-files",
            "-z",
            "--cached",
            "--ignored",
            "--exclude-standard",
        ];
        let call = own.call(words).with("GIT_INDEX_FILE", &files);
        let list = own.ask(&call.with("GIT_WORK_TREE", &folder).long()).await?;
        found.extend(paths_in(&list));
    }
    Ok(found)
}

/// Writes only the files with rules, as they are in this commit.
async fn write_rules(own: &StandIn<'_>, commit: &Commit, to: &Path) -> Result<(), GitError> {
    let index = own.name(&uuid::Uuid::new_v4().to_string());
    let read = own.call(["read-tree", commit.as_str()]).long();
    own.ask(&read.with("GIT_INDEX_FILE", &index)).await?;
    let list = own.call(["ls-files", "-z"]).with("GIT_INDEX_FILE", &index);
    let list = own.ask(&list).await?;
    let rules = paths_in(&list).filter(|path| path.file_name() == Some(OsStr::new(RULES)));
    check_out(own, &index, &rules.collect::<Vec<_>>(), to).await
}
