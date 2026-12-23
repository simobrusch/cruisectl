//! Commits that only one Git folder has, in words for the user.

use std::collections::HashSet;
use std::fmt::Write;
use std::path::PathBuf;

use jiff::Timestamp;

use super::entries::check_entries;
use super::error::GitError;
use super::program::failure;
use super::repo::Commit;
use super::sizes::Limits;
use super::stand_in::StandIn;
use super::status::paths_in;

/// More are not compared with the branch, since each needs a few commands.
const MOST_COMPARED: usize = 100;
const LONGEST_TITLE: usize = 200;

/// A commit that no branch has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostCommit {
    pub id: Commit,
    pub title: String,
    pub date: Option<Timestamp>,
    /// What it changes is in the branch, so it is only an earlier version of a
    /// commit there.
    pub is_amended: bool,
}

/// The commits that `which` finds and that are not `known`. What is known can
/// be missing here.
pub(super) async fn lost_commits(
    stand_in: &StandIn<'_>,
    which: &[&str],
    known: &str,
    tip: Option<&Commit>,
) -> Result<Vec<LostCommit>, GitError> {
    let words = [
        "log",
        "--stdin",
        "--ignore-missing",
        "-z",
        "--format=%H%x00%ct%x00%s",
    ];
    let words: Vec<&str> = words.iter().chain(which).copied().collect();
    let call = stand_in.words(&words).long();
    let answer = stand_in
        .answer(&call.input(stand_in.list(known.as_bytes())?))
        .await?;
    // It only warns about a name that it can't read, and leaves it out.
    if answer.code != Some(0) || !answer.errors.is_empty() {
        return Err(failure(&answer));
    }
    let parts: Vec<&[u8]> = answer.text.split(|byte| *byte == 0).collect();
    let (commits, _) = parts.as_chunks();
    // None may be left out, or nobody would hear of it.
    let found: Option<Vec<LostCommit>> = commits.iter().map(read).collect();
    let mut found = found.ok_or_else(|| failure(&answer))?;
    if let Some(tip) = tip {
        // What can't be compared counts as another change.
        if let Err(error) = compare(stand_in, &mut found, known, tip).await {
            tracing::warn!("could not compare commits with the branch: {error}");
        }
    }
    Ok(found)
}

/// An agent can make a commit with more files than anyone can list, so they are
/// counted first.
async fn compare(
    stand_in: &StandIn<'_>,
    found: &mut [LostCommit],
    known: &str,
    tip: &Commit,
) -> Result<(), GitError> {
    if found.is_empty() {
        return Ok(());
    }
    let ids: Vec<Commit> = found.iter().map(|commit| commit.id.clone()).collect();
    check_entries(stand_in, &(lines(&ids) + known), Limits::default()).await?;
    for commit in found.iter_mut().take(MOST_COMPARED) {
        commit.is_amended = is_in(stand_in, &commit.id, tip).await?;
    }
    Ok(())
}

fn read([id, date, title]: &[&[u8]; 3]) -> Option<LostCommit> {
    let title = String::from_utf8_lossy(title);
    let title = title.chars().filter(|c| !c.is_control());
    let date = String::from_utf8_lossy(date);
    Some(LostCommit {
        id: Commit::parse(&String::from_utf8_lossy(id))?,
        title: title.take(LONGEST_TITLE).collect(),
        date: date
            .parse()
            .ok()
            .and_then(|date| Timestamp::from_second(date).ok()),
        is_amended: false,
    })
}

/// Whether the branch has all files that the commit changed just as it left them.
async fn is_in(stand_in: &StandIn<'_>, commit: &Commit, tip: &Commit) -> Result<bool, GitError> {
    let words = [
        "diff-tree",
        "-r",
        "-z",
        "--root",
        "--no-commit-id",
        "--name-only",
    ];
    let words = [&words[..], &["-m", "--first-parent", commit.as_str()]].concat();
    let changed = stand_in.ask(&stand_in.words(&words)).await?;
    let words = [
        "diff-tree",
        "-r",
        "-z",
        "--name-only",
        tip.as_str(),
        commit.as_str(),
    ];
    let differs = stand_in.ask(&stand_in.call(words)).await?;
    let differs: HashSet<PathBuf> = paths_in(&differs).collect();
    Ok(paths_in(&changed).all(|path| !differs.contains(&path)))
}

/// The newest commits of all that isn't `known`: with these, nothing is lost.
pub(super) async fn heads(stand_in: &StandIn<'_>, known: &str) -> Result<Vec<Commit>, GitError> {
    let words = [
        "rev-list",
        "--parents",
        "--ignore-missing",
        "--stdin",
        "--all",
        "--reflog",
    ];
    let call = stand_in.call(words).long();
    let answer = stand_in
        .ask(&call.input(stand_in.list(known.as_bytes())?))
        .await?;
    let answer = String::from_utf8_lossy(&answer);
    let mut parents = HashSet::new();
    let mut commits = Vec::new();
    for line in answer.lines() {
        let mut ids = line.split(' ');
        commits.extend(ids.next().and_then(Commit::parse));
        parents.extend(ids);
    }
    commits.retain(|commit| !parents.contains(commit.as_str()));
    Ok(commits)
}

/// Lines for Git, one for each commit.
pub(super) fn lines(commits: &[Commit]) -> String {
    commits.iter().fold(String::new(), |mut lines, commit| {
        let _ = writeln!(lines, "{commit}");
        lines
    })
}
