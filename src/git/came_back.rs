//! Which of the commits that the remote has removed still count.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::PathBuf;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

use super::error::GitError;
use super::import::in_trash;
use super::memory::{Parents, Removed, below, branches, parents_in, tips};
use super::repo::Commit;
use super::stand_in::StandIn;
use super::store::Store;

/// How many commits are looked at first. It doubles until all is answered.
const FIRST: usize = 1000;

/// Whether a branch has a commit: first the commit, then the newest one of the
/// branch.
type Question = (Commit, String);

impl Store {
    /// Those whose branch doesn't have them back. Another branch doesn't count:
    /// it may lose the same commits later, and nobody would be asked then.
    /// Where the branch is as `before`, the answer is known. The caller limits
    /// the time.
    pub(super) async fn still_removed(
        &self,
        all: &[Removed],
        refs: &[u8],
        before: &[u8],
        since: i64,
    ) -> Result<Vec<Removed>, GitError> {
        let earlier: HashMap<&[u8], &str> = branches(before).collect();
        let now: HashMap<&[u8], &str> = branches(refs).collect();
        let question = |one: &Removed| {
            let newest = now.get(&one.branch[..])?;
            let is_known = one.since < since && earlier.get(&one.branch[..]) == Some(newest);
            (!is_known).then(|| (one.tip.clone(), (*newest).to_string()))
        };
        let gone = self.not_at_remote(all).await?;
        let open = all.iter().filter(|one| !gone.contains(&one.tip));
        let open: HashSet<Question> = open.filter_map(question).collect();
        let back = self.walk(open).await?;
        let is_back = |one: &Removed| question(one).is_some_and(|one| back.contains(&one));
        Ok(all.iter().filter(|one| !is_back(one)).cloned().collect())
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

    /// The questions whose answer is yes. Goes back in time from all commits at
    /// once, only as far as needed: mostly a branch has just moved on.
    async fn walk(&self, mut open: HashSet<Question>) -> Result<HashSet<Question>, GitError> {
        let mut back = HashSet::new();
        if open.is_empty() {
            return Ok(back);
        }
        let starts = open.iter().flat_map(|(tip, newest)| [tip.as_str(), newest]);
        let list: String = starts.map(|id| format!("{id}\n")).collect();
        let failed = |error: std::io::Error| GitError::Failed(error.kind().to_string());
        let call = self.call(["rev-list", "--parents", "--stdin"]);
        let mut talk = self.git.talk(&call)?;
        if let Some(mut questions) = talk.questions.take() {
            let written = questions.write_all(list.as_bytes()).await;
            written.map_err(failed)?;
        }
        let mut lines = talk.answers.lines();
        let mut known = Parents::new();
        let mut count = FIRST;
        loop {
            let mut is_all = false;
            while known.len() < count && !is_all {
                match lines.next_line().await.map_err(failed)? {
                    Some(line) => known.extend(parents_in(line.as_bytes())),
                    None => is_all = true,
                }
            }
            let (yes, rest) = open.into_iter().partition(|one| has(one, &known));
            open = rest;
            back.extend::<HashSet<Question>>(yes);
            if is_all && list.lines().any(|id| !known.contains_key(id)) {
                return Err(GitError::Failed("a commit is missing".to_string()));
            }
            if is_all || open.is_empty() {
                return Ok(back);
            }
            count *= 2;
        }
    }

    /// The work folders, also those in the trash: they can come back.
    pub(super) fn clones(&self) -> Vec<PathBuf> {
        let places = ["work", "trash"].map(|kind| self.inside(kind));
        let folders = places.into_iter().flatten();
        folders.filter(|path| path.join(".git").is_dir()).collect()
    }

    fn inside(&self, kind: &str) -> Vec<PathBuf> {
        let place = self.data.join(kind).join(self.repo.name.as_str());
        let entries = fs::read_dir(place).into_iter().flatten().flatten();
        entries.map(|entry| entry.path()).collect()
    }

    /// Everything of a story that `known` doesn't leave out.
    async fn used_in(&self, own: &StandIn<'_>, known: &str) -> Result<Parents, GitError> {
        let words = [
            "rev-list",
            "--parents",
            "--ignore-missing",
            // A clone has all branches and tags of the remote.
            "--exclude=refs/remotes/*",
            "--exclude=refs/tags/*",
            "--all",
            "--stdin",
        ];
        let call = own.call(words).long().input(own.list(known.as_bytes())?);
        Ok(parents_in(&own.ask(&call).await?))
    }

    /// The commits that no story has anything of, and that are not at the
    /// remote any more.
    pub(super) async fn out_of_reach(&self, all: &[Removed]) -> Result<HashSet<Commit>, GitError> {
        let known = self.without_known().await?;
        let mut used = HashSet::new();
        let clones = self.clones();
        let agents = clones.iter().map(|folder| in_trash(folder));
        let agents = agents.filter(|git| git.is_dir());
        // An old one can be put back.
        let others = ["agents", "git/old"].map(|kind| self.inside(kind));
        for git in agents.chain(others.into_iter().flatten()) {
            let agent = StandIn::of_agent(self, &git).await?;
            used.extend(self.used_in(&agent, &known).await?.into_keys());
        }
        for folder in &clones {
            let own = StandIn::of_folder(self, folder).await?;
            used.extend(self.used_in(&own, &known).await?.into_keys());
        }
        let call = self.call(["rev-list", "--parents", "--stdin"]).long();
        let old = self.ask_with(call, (tips(all) + &known).as_bytes()).await?;
        let old = parents_in(&old);
        let is_out = |one: &&Removed| {
            let gone = below(&[one], &old);
            !gone.is_empty() && gone.iter().all(|id| !used.contains(*id))
        };
        Ok(all
            .iter()
            .filter(is_out)
            .map(|one| one.tip.clone())
            .collect())
    }
}

/// Whether the branch leads to the commit, as far as these are known.
fn has((tip, newest): &Question, known: &Parents) -> bool {
    let mut seen = HashSet::from([newest.as_str()]);
    let mut open = VecDeque::from([newest.as_str()]);
    while let Some(id) = open.pop_front() {
        if id == tip.as_str() {
            return true;
        }
        let parents = known.get(id).into_iter().flatten();
        open.extend(parents.map(String::as_str).filter(|id| seen.insert(id)));
    }
    false
}
