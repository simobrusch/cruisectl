//! Remembers what the remote has removed.
//!
//! Someone may have rewritten a branch to get rid of a secret. Nothing in a work
//! folder can tell that: any `git fetch` there forgets where a branch was. So
//! the store compares the branches before and after each fetch. It can't see what
//! came and went between two of them.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;

use super::error::GitError;
use super::files::on_disk;
use super::lock::Lock;
use super::program::failure;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::store::Store;
use crate::files::replace;

/// Then come the time, what happened, the commit and the branch.
const REMOVED: &str = "refs/cruisectl/removed";
const LONGEST: Duration = Duration::from_secs(90 * 24 * 60 * 60);
const MOST: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    /// The branch is still there, but without this commit.
    Rewritten,
    /// Mostly to tidy up after a merge.
    Deleted,
}

impl How {
    fn name(self) -> &'static str {
        match self {
            Self::Rewritten => "rewritten",
            Self::Deleted => "deleted",
        }
    }
}

/// The newest commit of a branch before the remote took it away.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Removed {
    tip: Commit,
    /// In milliseconds.
    since: i64,
    how: How,
    /// As the remote writes it, which doesn't have to be text.
    branch: Vec<u8>,
}

impl Removed {
    fn name(&self) -> Vec<u8> {
        let (since, how, tip) = (self.since, self.how.name(), &self.tip);
        let start = format!("{REMOVED}/{since}/{how}/{tip}/");
        [start.as_bytes(), &self.branch].concat()
    }

    fn parse(line: &[u8]) -> Option<Self> {
        let name = line.splitn(2, |byte| *byte == b' ').nth(1)?;
        let name = name.strip_prefix(REMOVED.as_bytes())?.strip_prefix(b"/")?;
        let mut parts = name.splitn(4, |byte| *byte == b'/');
        let mut text = || std::str::from_utf8(parts.next()?).ok();
        let since = text()?.parse().ok()?;
        let how = text()?;
        let how = [How::Rewritten, How::Deleted]
            .into_iter()
            .find(|known| known.name() == how)?;
        Some(Self {
            tip: Commit::parse(text()?)?,
            since,
            how,
            branch: parts.next()?.to_vec(),
        })
    }
}

/// Commits that a push would bring back.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct BroughtBack {
    /// From branches that were rewritten.
    pub rewritten: usize,
    /// From other branches that were deleted, with their names.
    pub deleted: Vec<(String, Vec<Commit>)>,
}

impl Store {
    /// Takes over what changed at the remote, and remembers what it removed.
    pub(super) async fn fetch_and_compare(&self, lock: &Arc<Lock>) -> Result<(), GitError> {
        // One that was cut off may have changed some branches already.
        self.compare().await?;
        let before = self.refs().await?;
        let file = self.beside(".before");
        on_disk(move || replace(&file, &before).map_err(|error| GitError::file(&file, &error)))
            .await?;
        let fetched = self.fetch_all(lock).await;
        fetched.and(self.compare().await)
    }

    /// Compares the branches with those from before the last fetch, if that
    /// wasn't done yet.
    async fn compare(&self) -> Result<(), GitError> {
        let file = self.beside(".before");
        let before = match fs::read(&file) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            before => before.map_err(|error| GitError::file(&file, &error))?,
        };
        let now = Timestamp::now().as_millisecond();
        let old = self.removed().await?;
        let refs = self.refs().await?;
        let mut all = old.clone();
        all.extend(changes(&before, &refs, now));
        let kept = newest(self.still_removed(all, &refs).await?, now);
        let is_in = |list: &[Removed], one: &Removed| list.contains(one);
        let mut lines = Vec::new();
        for one in kept.iter().filter(|one| !is_in(&old, one)) {
            let tip = format!(" {}\n", one.tip);
            lines.extend([b"update ", &one.name()[..], tip.as_bytes()].concat());
        }
        for one in old.iter().filter(|one| !is_in(&kept, one)) {
            lines.extend([b"delete ", &one.name()[..], b"\n"].concat());
        }
        if !lines.is_empty() {
            let call = self.call(["update-ref", "--no-deref", "--stdin"]);
            self.ask_with(call, &lines).await?;
        }
        fs::remove_file(&file).map_err(|error| GitError::file(&file, &error))
    }

    async fn removed(&self) -> Result<Vec<Removed>, GitError> {
        let format = "--format=%(objectname) %(refname)";
        let call = self.call(["for-each-ref", format, REMOVED]);
        let answer = self.git.ask(&call).await?;
        let lines = answer.split(|byte| *byte == b'\n');
        Ok(lines.filter_map(Removed::parse).collect())
    }

    /// Those that the remote doesn't have back. After a branch was rewritten,
    /// only that branch counts: others may lose the same commits later, and
    /// nobody could tell then that it was more than tidying up.
    async fn still_removed(
        &self,
        all: Vec<Removed>,
        refs: &[u8],
    ) -> Result<Vec<Removed>, GitError> {
        let gone = self.not_at_remote(&all).await?;
        let now: HashMap<&[u8], &str> = branches(refs).collect();
        let mut kept = Vec::new();
        for one in all {
            let is_back = match (one.how, now.get(&one.branch[..])) {
                _ if gone.contains(&one.tip) => false,
                (How::Rewritten, Some(tip)) => self.is_before(&one.tip, tip).await?,
                (How::Rewritten, None) => false,
                (How::Deleted, _) => true,
            };
            if !is_back {
                kept.push(one);
            }
        }
        Ok(kept)
    }

    async fn is_before(&self, old: &Commit, new: &str) -> Result<bool, GitError> {
        let call = self.call(["merge-base", "--is-ancestor", old.as_str(), new]);
        let answer = self.git.answer(&call.long()).await?;
        match answer.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(failure(&answer)),
        }
    }

    /// Those of the tips that no branch or tag of the remote contains.
    async fn not_at_remote(&self, all: &[Removed]) -> Result<HashSet<Commit>, GitError> {
        if all.is_empty() {
            return Ok(HashSet::new());
        }
        let list = tips(all) + &self.without_known().await?;
        let call = self.call(["rev-list", "--stdin"]).long();
        let answer = self.ask_with(call, list.as_bytes()).await?;
        let answer = String::from_utf8_lossy(&answer);
        Ok(answer.lines().filter_map(Commit::parse).collect())
    }

    /// What a push of `commit` to `branch` would bring back. `known` leaves out
    /// what the remote has. What happened to the branch itself doesn't count.
    pub(super) async fn brought_back(
        &self,
        own: &StandIn<'_>,
        commit: &Commit,
        branch: &str,
        known: &str,
    ) -> Result<BroughtBack, GitError> {
        let (removed, branch) = (self.removed().await?, branch.as_bytes());
        if removed.iter().all(|one| one.branch == branch) {
            return Ok(BroughtBack::default());
        }
        let new = parents(own, &format!("{commit}\n{known}")).await?;
        let old = parents(own, &(tips(&removed) + known)).await?;
        Ok(sort_out(&removed, branch, &new, &old))
    }
}

type Parents = HashMap<String, Vec<String>>;

/// The commits that a list for Git names, each with its parents.
async fn parents(own: &StandIn<'_>, list: &str) -> Result<Parents, GitError> {
    let call = own.call(["rev-list", "--parents", "--stdin"]).long();
    let answer = own.ask(&call.input(own.list(list.as_bytes())?)).await?;
    let answer = String::from_utf8_lossy(&answer);
    let lines = answer.lines().filter_map(|line| {
        let mut ids = line.split(' ').map(str::to_string);
        Some((ids.next()?, ids.collect()))
    });
    Ok(lines.collect())
}

fn sort_out(removed: &[Removed], branch: &[u8], new: &Parents, old: &Parents) -> BroughtBack {
    let (own, others): (Vec<&Removed>, _) = removed.iter().partition(|one| one.branch == branch);
    let (deleted, rewritten): (Vec<&Removed>, Vec<&Removed>) =
        others.iter().partition(|one| one.how == How::Deleted);
    // Someone may have built on the story, so its commits are in there too.
    let own = below(&own, old);
    let names: BTreeSet<&[u8]> = deleted.iter().map(|one| &one.branch[..]).collect();
    let of = |name: &[u8]| {
        let tips = deleted.iter().filter(|one| one.branch == name);
        let mut found = below(&tips.copied().collect::<Vec<_>>(), old);
        found.retain(|id| new.contains_key(*id) && !own.contains(id));
        let mut found: Vec<Commit> = found.into_iter().filter_map(Commit::parse).collect();
        found.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        (readable(name), found)
    };
    let deleted = names.into_iter().map(of);
    let mut rewritten = below(&rewritten, old);
    rewritten.retain(|id| new.contains_key(*id));
    BroughtBack {
        rewritten: rewritten.len(),
        deleted: deleted.filter(|(_, found)| !found.is_empty()).collect(),
    }
}

/// These commits and all before them.
fn below<'a>(tips: &[&'a Removed], parents: &'a Parents) -> HashSet<&'a str> {
    let mut found = HashSet::new();
    let mut open: Vec<&str> = tips.iter().map(|one| one.tip.as_str()).collect();
    while let Some(id) = open.pop() {
        // What isn't in the list is at the remote.
        let Some(before) = parents.get(id) else {
            continue;
        };
        if found.insert(id) {
            open.extend(before.iter().map(String::as_str));
        }
    }
    found
}

fn tips(all: &[Removed]) -> String {
    all.iter().map(|one| format!("{}\n", one.tip)).collect()
}

/// A `\` can't be in the name of a branch, so two names stay different.
fn readable(name: &[u8]) -> String {
    let parts = name.utf8_chunks();
    let parts = parts.map(|part| format!("{}{}", part.valid(), part.invalid().escape_ascii()));
    parts.collect()
}

/// The branches in a list from [`Store::refs`], each with its newest commit.
fn branches(list: &[u8]) -> impl Iterator<Item = (&[u8], &str)> {
    let lines = list.split(|byte| *byte == b'\n');
    lines.filter_map(|line| {
        let space = line.iter().position(|byte| *byte == b' ')?;
        let name = line[space + 1..].strip_prefix(b"refs/heads/")?;
        Some((name, std::str::from_utf8(&line[..space]).ok()?))
    })
}

/// The branches that are gone or lead somewhere else now.
fn changes(before: &[u8], after: &[u8], now: i64) -> Vec<Removed> {
    let after: HashMap<&[u8], &str> = branches(after).collect();
    let changed = branches(before).filter_map(|(branch, id)| {
        let how = match after.get(branch) {
            Some(new) if *new == id => return None,
            Some(_) => How::Rewritten,
            None => How::Deleted,
        };
        Some(Removed {
            tip: Commit::parse(id)?,
            since: now,
            how,
            branch: branch.to_vec(),
        })
    });
    changed.collect()
}

/// Without those that are too old, and not too many.
fn newest(mut all: Vec<Removed>, now: i64) -> Vec<Removed> {
    let longest = i64::try_from(LONGEST.as_millis()).unwrap_or(i64::MAX);
    all.retain(|one| now.saturating_sub(one.since) < longest);
    all.sort_by_key(|one| std::cmp::Reverse(one.since));
    all.truncate(MOST);
    all
}
