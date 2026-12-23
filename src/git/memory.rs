//! Remembers what the remote has removed.
//!
//! Someone may have rewritten a branch to get rid of a secret. Nothing in a work
//! folder can tell that: any `git fetch` there forgets where a branch was. So
//! the store compares the branches before and after each fetch. It can't see what
//! came and went between two of them, and it knows commits by their IDs: one that
//! a rebase or cherry-pick has made anew is another one.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use tokio::time::{Instant, timeout_at};

use super::error::GitError;
use super::files::on_disk;
use super::lock::Lock;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::store::Store;
use crate::files::replace;

/// Then come the time, what happened, the commit and the branch.
const REMOVED: &str = "refs/cruisectl/removed";
const LONGEST: Duration = Duration::from_secs(90 * 24 * 60 * 60);
const MOST: usize = 2000;
/// Starts the last line of the list from before a fetch, then comes its length.
const END: &str = "end ";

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
pub(super) struct Removed {
    pub tip: Commit,
    /// In milliseconds.
    pub since: i64,
    how: How,
    /// As the remote writes it, which doesn't have to be text.
    pub branch: Vec<u8>,
}

impl Removed {
    fn deleted(tip: &Commit, since: i64, branch: &[u8]) -> Self {
        Self {
            tip: tip.clone(),
            since,
            how: How::Deleted,
            branch: branch.to_vec(),
        }
    }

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
    /// From branches that were deleted, and from `branch` itself, with their
    /// names.
    pub deleted: Vec<(String, Vec<Commit>)>,
}

impl Store {
    /// Takes over what changed at the remote, and remembers what it removed.
    pub(super) async fn fetch_and_compare(
        &self,
        lock: &Arc<Lock>,
        time: Duration,
    ) -> Result<(), GitError> {
        // One that was cut off may have changed some branches already.
        self.compare().await?;
        let before = with_end(self.refs().await?);
        let file = self.beside(".before");
        on_disk(move || replace(&file, &before).map_err(|error| GitError::file(&file, &error)))
            .await?;
        let fetched = self.fetch_all(lock, time).await;
        fetched.and(self.compare().await)
    }

    /// Compares the branches with those from before the last fetch, if that
    /// wasn't done yet. Nobody else gets the store meanwhile, so it only thinks
    /// for as long as one action may work on a story.
    async fn compare(&self) -> Result<(), GitError> {
        let file = self.beside(".before");
        let before = match fs::read(&file) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            before => before.map_err(|error| GitError::file(&file, &error))?,
        };
        let end = Instant::now() + self.git.times.story;
        let now = Timestamp::now().as_millisecond();
        let old = self.removed().await?;
        let refs = self.refs().await?;
        let mut all = old.clone();
        let before = if let Some(before) = whole(&before) {
            all.extend(changes(before, &refs, now));
            before
        } else {
            tracing::warn!("{} is damaged", file.display());
            // Without all of the notes, the list has to stay.
            let noted = timeout_at(end, self.note_all_stories()).await;
            noted.map_err(|_| GitError::TimedOut)?;
            &[]
        };
        let work = self.still_removed(&all, &refs, before, now);
        let all = match in_time(end, work).await {
            Err(GitError::TimedOut) => {
                tracing::warn!("no time to look which removed commits are back: all are kept");
                all
            }
            looked => looked?,
        };
        let kept = self.not_too_many(recent(all, now), end).await;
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

    /// Forgets the oldest ones that no story and no branch or tag of the remote
    /// has. If the others are too many, they stay all the same.
    async fn not_too_many(&self, all: Vec<Removed>, end: Instant) -> Vec<Removed> {
        if all.len() <= MOST {
            return all;
        }
        let unused = in_time(end, self.out_of_reach(&all)).await;
        let unused = unused.unwrap_or_else(|error| {
            tracing::warn!("could not find out which commits the stories have: {error}");
            HashSet::new()
        });
        let (mut spare, mut kept): (Vec<Removed>, Vec<Removed>) =
            all.into_iter().partition(|one| unused.contains(&one.tip));
        let room = MOST.saturating_sub(kept.len());
        let (count, more) = (spare.len().saturating_sub(room), kept.len());
        tracing::warn!("{count} commits that the remote removed are forgotten, {more} are needed");
        spare.truncate(room);
        kept.append(&mut spare);
        kept
    }

    async fn removed(&self) -> Result<Vec<Removed>, GitError> {
        let format = "--format=%(objectname) %(refname)";
        let call = self.call(["for-each-ref", format, REMOVED]);
        let answer = self.git.ask(&call).await?;
        let lines = answer.split(|byte| *byte == b'\n');
        Ok(lines.filter_map(Removed::parse).collect())
    }

    /// What a push of `commit` to `branch` would bring back. `known` leaves out
    /// what the remote has.
    pub(super) async fn brought_back(
        &self,
        own: &StandIn<'_>,
        commit: &Commit,
        branch: &str,
        known: &str,
    ) -> Result<BroughtBack, GitError> {
        let (mut removed, branch) = (self.removed().await?, branch.as_bytes());
        // Nobody has seen these at the remote, so they count as gone again.
        let now = Timestamp::now().as_millisecond();
        let sent = own.sent().await?;
        removed.extend(sent.iter().map(|tip| Removed::deleted(tip, now, branch)));
        if removed.is_empty() {
            return Ok(BroughtBack::default());
        }
        let new = parents(own, &format!("{commit}\n{known}")).await?;
        let old = parents(own, &(tips(&removed) + known)).await?;
        Ok(sort_out(&removed, branch, &new, &old))
    }
}

/// Only for work that may be stopped at any point.
async fn in_time<T>(
    end: Instant,
    work: impl Future<Output = Result<T, GitError>>,
) -> Result<T, GitError> {
    let done = timeout_at(end, work).await;
    done.unwrap_or(Err(GitError::TimedOut))
}

pub(super) type Parents = HashMap<String, Vec<String>>;

/// The commits that a list for Git names, each with its parents.
async fn parents(own: &StandIn<'_>, list: &str) -> Result<Parents, GitError> {
    let call = own.call(["rev-list", "--parents", "--stdin"]).long();
    let answer = own.ask(&call.input(own.list(list.as_bytes())?)).await?;
    Ok(parents_in(&answer))
}

/// Reads the output of `git rev-list --parents`.
pub(super) fn parents_in(answer: &[u8]) -> Parents {
    let answer = String::from_utf8_lossy(answer);
    let lines = answer.lines().filter_map(|line| {
        let mut ids = line.split(' ').map(str::to_string);
        Some((ids.next()?, ids.collect()))
    });
    lines.collect()
}

fn sort_out(removed: &[Removed], branch: &[u8], new: &Parents, old: &Parents) -> BroughtBack {
    // What happened to the story's own branch can always be agreed to.
    let is_question = |one: &&Removed| one.how == How::Deleted || one.branch == branch;
    let (deleted, rewritten): (Vec<&Removed>, _) = removed.iter().partition(is_question);
    let tips_of = |name: &[u8]| {
        let tips = deleted.iter().filter(|one| one.branch == name);
        below(&tips.copied().collect::<Vec<_>>(), old)
    };
    // Someone may have built on the story. Its commits are only named once.
    let own = tips_of(branch);
    let names: BTreeSet<&[u8]> = deleted.iter().map(|one| &one.branch[..]).collect();
    let of = |name: &[u8]| {
        let mut found = tips_of(name);
        found.retain(|id| new.contains_key(*id) && (name == branch || !own.contains(id)));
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
pub(super) fn below<'a>(tips: &[&'a Removed], parents: &'a Parents) -> HashSet<&'a str> {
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

pub(super) fn tips(all: &[Removed]) -> String {
    all.iter().map(|one| format!("{}\n", one.tip)).collect()
}

/// A `\` can't be in the name of a branch, so two names stay different.
fn readable(name: &[u8]) -> String {
    let parts = name.utf8_chunks();
    let parts = parts.map(|part| format!("{}{}", part.valid(), part.invalid().escape_ascii()));
    parts.collect()
}

/// Shows later that nothing of the list is missing.
pub(super) fn with_end(mut list: Vec<u8>) -> Vec<u8> {
    let end = format!("{END}{}\n", list.len());
    list.extend(end.as_bytes());
    list
}

/// The list from before a fetch, or `None` if it is damaged.
fn whole(list: &[u8]) -> Option<&[u8]> {
    let start = list.strip_suffix(b"\n")?;
    let line = start.iter().rposition(|byte| *byte == b'\n');
    let (list, end) = start.split_at(line.map_or(0, |at| at + 1));
    let is_whole = end == format!("{END}{}", list.len()).as_bytes();
    let is_line = |line: &[u8]| {
        let space = line.iter().position(|byte| *byte == b' ');
        let (id, name) = line.split_at(space.unwrap_or(line.len()));
        let id = std::str::from_utf8(id).ok().and_then(Commit::parse);
        id.is_some() && name.starts_with(b" refs/")
    };
    let mut lines = list.split(|byte| *byte == b'\n');
    let is_fine = is_whole && lines.all(|line| line.is_empty() || is_line(line));
    is_fine.then_some(list)
}

/// The branches in a list from [`Store::refs`], each with its newest commit.
pub(super) fn branches(list: &[u8]) -> impl Iterator<Item = (&[u8], &str)> {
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

/// Without those that are too old, the newest first.
fn recent(mut all: Vec<Removed>, now: i64) -> Vec<Removed> {
    let longest = i64::try_from(LONGEST.as_millis()).unwrap_or(i64::MAX);
    all.retain(|one| now.saturating_sub(one.since) < longest);
    all.sort_by_key(|one| std::cmp::Reverse(one.since));
    all
}
