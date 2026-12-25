//! All repos of the settings, as the engine keeps them.
//!
//! The engine asks every few seconds, and what is due is decided here: a list costs
//! GitHub much more time than one pull request.

mod details;
mod pipelines;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::budget::{Api, Pace};
use super::error::Failed;
use super::found::{Found, Missing};
use super::prs::{self, About, Listed, WithList, WithOne};
use super::reader::Reader;
use super::runs::Runs;
use super::signal::Signal;
use crate::domain::{ItemRef, Pr, PrId, Repo, Run};
use crate::ports::{GitHubAsk, GitHubData, GitHubFetched, GitHubItem, GitHubPart};

/// GitHub took up to 9 of its 10 seconds for a page of 20.
const PER_PAGE: usize = 10;
const MOST_PRS: usize = 100;
/// Between two looks at the list of a repo.
const PAUSE: Duration = Duration::from_secs(60);
/// A list with many pages waits longer: this for each of them, from all repos.
const PAUSE_PER_PAGE: Duration = Duration::from_secs(4);
/// No further list starts after this time, so that what is there gets shown and
/// what is on the screen stays fresh. The others come in the next round.
const ROUND: Duration = Duration::from_secs(15);
const NEARLY_USED_UP: &str = "Most of what GitHub allows per hour is used up. \
    The pull requests are read again later.";

/// What a login looks after.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Watched {
    /// With their owners, such as `shop/pay`.
    pub repos: Vec<String>,
    /// Accounts of people that count as an AI.
    pub ai_reviewers: Vec<String>,
    /// Whether this login may ask for the names of teams.
    pub teams: bool,
    /// Whether GitHub tells this login what is new.
    pub notifications: bool,
}

/// What was read when.
#[derive(Debug, Default)]
pub(super) struct Lists {
    watched: Mutex<Watched>,
    rhythm: Mutex<Rhythm>,
    runs: Runs,
    is_urgent: AtomicBool,
    /// GitHub refused a whole question, as the login has no right to something in it.
    lacks_right: AtomicBool,
}

impl Lists {
    pub fn new(watched: Watched) -> Self {
        Self {
            watched: Mutex::new(watched),
            ..Self::default()
        }
    }

    pub fn watch(&self, repos: Vec<String>, ai_reviewers: Vec<String>) {
        let mut watched = lock(&self.watched);
        (watched.repos, watched.ai_reviewers) = (repos, ai_reviewers);
        self.read_all_soon();
    }

    pub fn watched(&self) -> Watched {
        lock(&self.watched).clone()
    }

    pub fn ai_reviewers(&self) -> Vec<String> {
        lock(&self.watched).ai_reviewers.clone()
    }

    /// Whether a new login might read more. The rights of a token can change while it
    /// stays the same, and GitHub names them only at a login.
    pub fn could_gain(&self) -> bool {
        !lock(&self.watched).teams || self.lacks_right.load(Ordering::Relaxed)
    }

    /// The next round reads all of them, whenever that was done last.
    pub fn read_all_soon(&self) {
        self.is_urgent.store(true, Ordering::Relaxed);
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Debug, Default)]
struct Rhythm {
    turns: HashMap<String, Turn>,
    runs: pipelines::Turns,
    details: details::Details,
    signal: Signal,
    /// Repos in small letters that have news.
    news: HashSet<String>,
}

/// The last look at the list of a repo.
#[derive(Clone, Debug)]
struct Turn {
    ended: Instant,
    pages: u32,
    /// It stays until the next look, since the engine forgets it every time.
    problem: Option<String>,
}

impl Rhythm {
    /// The repos whose turn it is, those first that waited longest.
    fn due<'a>(&self, repos: &'a [String], pace: Pace) -> Vec<&'a String> {
        let pages: u32 = self.turns.values().map(|turn| turn.pages).sum();
        let pause = PAUSE.max(PAUSE_PER_PAGE * pages);
        let pause = match pace {
            Pace::Normal => pause,
            Pace::Slow => pause * 2,
            Pace::OnlyUser => return Vec::new(),
        };
        let is_due = |repo: &&String| {
            let has_news = self.news.contains(&repo.to_lowercase());
            let pause = if has_news { pause / 2 } else { pause };
            let turn = self.turns.get(*repo);
            turn.is_none_or(|turn| turn.ended.elapsed() >= pause)
        };
        let mut due: Vec<_> = repos.iter().filter(is_due).collect();
        due.sort_by_key(|repo| self.turns.get(*repo).map(|turn| turn.ended));
        due
    }
}

/// What the list of a repo lacks.
#[derive(Debug, Default)]
struct Lacks {
    /// There are more than we read.
    has_more: bool,
    /// GitHub didn't give all that we asked for.
    has_holes: bool,
    /// What GitHub says about that, if anything.
    why: Option<String>,
}

impl Lacks {
    /// The first reason counts, as the others are the same most of the time.
    fn some(&mut self, why: Option<String>) {
        self.has_holes = true;
        self.why = self.why.take().or(why);
    }

    fn is_anything(&self) -> bool {
        self.has_more || self.has_holes
    }

    fn text(self, repo: &str) -> Option<String> {
        let more = self.has_more.then(|| {
            format!(
                "{repo} has more than {MOST_PRS} open pull requests. \
                 Only the {MOST_PRS} that changed last are shown."
            )
        });
        let next = "Open the repo on GitHub to see all of them.";
        let holes = self.has_holes.then(|| {
            let why = self.why.unwrap_or_else(|| next.into());
            format!("{repo}: GitHub left out some of the open pull requests. {why}")
        });
        let texts: Vec<_> = more.into_iter().chain(holes).collect();
        (!texts.is_empty()).then(|| texts.join(" "))
    }
}

/// Everything that one round has read so far.
struct Round<'a> {
    on: &'a Reader,
    lists: &'a Lists,
    watched: &'a Watched,
    abouts: HashMap<String, About>,
    /// The pull requests as they came. What becomes of them also depends on what is
    /// read later in the round.
    listed: Vec<Listed>,
    read: HashSet<String>,
    runs: Vec<Run>,
    /// The repos whose runs were read.
    read_runs_of: HashSet<String>,
    cut: Vec<GitHubPart>,
    gone: Vec<GitHubItem>,
    problems: Vec<String>,
}

pub(super) async fn fetch(
    on: &Reader,
    lists: &Lists,
    ask: &GitHubAsk,
) -> Result<GitHubFetched, Failed> {
    let started = Instant::now();
    let is_urgent = lists.is_urgent.swap(false, Ordering::Relaxed);
    let watched = lists.watched();
    let mut rhythm = lock(&lists.rhythm).clone();
    if ask.whole || is_urgent {
        rhythm.turns.clear();
        rhythm.runs.clear();
        rhythm.details.read_all_soon();
    }
    rhythm.turns.retain(|repo, _| watched.repos.contains(repo));
    rhythm.runs.retain(|repo, _| watched.repos.contains(repo));
    let is_watched = |repo: &str| watched.repos.iter().any(|known| known == repo);
    rhythm.details.retain(is_watched);
    let mut round = Round::new(on, lists, &watched);

    let on_screen = match &ask.on_screen {
        Some(ItemRef::Pr(id)) => Some(id),
        _ => None,
    };
    let pace = on.pace(Api::GraphQl);
    let unsettled = match pace {
        Pace::OnlyUser => Vec::new(),
        Pace::Normal | Pace::Slow => rhythm.details.unsettled(),
    };
    for id in by_name(on_screen, &ask.changed, &unsettled) {
        round.read_one(id).await?;
    }
    if watched.notifications && ask.watched {
        rhythm.news.extend(rhythm.signal.look(on).await);
    }
    for repo in rhythm.due(&watched.repos, pace) {
        if started.elapsed() >= ROUND {
            break;
        }
        let turn = round.read_list(repo).await?;
        rhythm.news.remove(&repo.to_lowercase());
        rhythm.turns.insert(repo.clone(), turn);
    }
    let details = &mut rhythm.details;
    round
        .read_details(details, on_screen, pace, started)
        .await?;
    round.read_runs(ask, &mut rhythm.runs, started).await?;
    // Only a round that comes to its end counts.
    let problems = watched
        .repos
        .iter()
        .filter_map(|repo| rhythm.turns.get(repo));
    let problems = problems.filter_map(|turn| turn.problem.clone());
    round.problems.extend(problems);
    if pace == Pace::OnlyUser {
        round.problems.push(NEARLY_USED_UP.into());
    }
    round.tell_problems_of_details(&rhythm.details);
    round.tell_problems_of_runs(&rhythm.runs);
    let prs = round.made(&rhythm.details);
    *lock(&lists.rhythm) = rhythm;
    Ok(round.fetched(ask, prs))
}

/// What the user looks at, what the engine names, and what GitHub may know by now.
fn by_name<'a>(
    on_screen: Option<&'a PrId>,
    changed: &'a [PrId],
    unsettled: &'a [PrId],
) -> Vec<&'a PrId> {
    let mut all: Vec<&PrId> = Vec::new();
    for id in on_screen.into_iter().chain(changed).chain(unsettled) {
        if !all.contains(&id) {
            all.push(id);
        }
    }
    all
}

/// Whether the other repos would fail in the same way.
pub(super) fn concerns_all(error: &Failed) -> bool {
    matches!(
        error,
        Failed::Offline | Failed::Login(_) | Failed::Limit { .. } | Failed::NotSent(_)
    )
}

impl<'a> Round<'a> {
    fn new(on: &'a Reader, lists: &'a Lists, watched: &'a Watched) -> Self {
        Self {
            on,
            lists,
            watched,
            abouts: HashMap::new(),
            listed: Vec::new(),
            read: HashSet::new(),
            runs: Vec::new(),
            read_runs_of: HashSet::new(),
            cut: Vec::new(),
            gone: Vec::new(),
            problems: Vec::new(),
        }
    }

    async fn ask<T: DeserializeOwned + Send + 'static>(
        &self,
        question: &'static str,
        variables: Value,
    ) -> Result<Found<T>, Failed> {
        let found = self.on.ask(question, variables).await;
        if let Err(error) = &found {
            self.note_right(error);
        }
        found
    }

    /// A new login might have the right that this one lacks.
    fn note_right(&self, error: &Failed) {
        if matches!(error, Failed::MissingRight { .. }) {
            self.lists.lacks_right.store(true, Ordering::Relaxed);
        }
    }

    async fn read_one(&mut self, id: &PrId) -> Result<(), Failed> {
        let Some((owner, name)) = id.repo.split_once('/') else {
            return Ok(());
        };
        if !self.watched.repos.contains(&id.repo) {
            return Ok(());
        }
        let variables = json!({"owner": owner, "name": name, "number": id.number});
        let question = prs::one_pr(self.watched.teams);
        let found = self.ask::<prs::Answer<WithOne>>(question, variables);
        let (answer, missing) = match found.await {
            Ok(found) => found.split(),
            Err(error) if concerns_all(&error) => return Err(error),
            Err(error) => {
                self.problems.push(format!("{id}: {error}"));
                return Ok(());
            }
        };
        let path = "repository.pullRequest";
        let repo = answer.repository;
        if let Some(node) = repo.pull_request {
            let right = repo.about.right();
            let listed = Listed::new(&id.repo, right, node, missing.as_ref(), path);
            self.listed.push(listed);
        } else if is_not_found(missing.as_ref(), path) {
            self.gone.push(GitHubItem::Pr(id.clone()));
        } else {
            self.problems.push(format!("{id}: Couldn't be read."));
        }
        self.abouts.insert(id.repo.clone(), repo.about);
        Ok(())
    }

    /// Reads the open ones of a repo. If a page fails, none of them count: the
    /// engine would take those that are missing for closed ones.
    async fn read_list(&mut self, repo: &str) -> Result<Turn, Failed> {
        let mut pages = 0;
        let read = self.pages_of(repo, &mut pages).await;
        if read.as_ref().is_ok_and(Lacks::is_anything) {
            self.cut.push(GitHubPart::Prs(repo.into()));
        }
        let problem = match read {
            Ok(lacks) => lacks.text(repo),
            Err(error) if concerns_all(&error) => return Err(error),
            Err(error) => Some(format!("{repo}: {error}")),
        };
        Ok(Turn {
            ended: Instant::now(),
            pages,
            problem,
        })
    }

    async fn pages_of(&mut self, repo: &str, pages: &mut u32) -> Result<Lacks, Failed> {
        let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
        let question = prs::open_prs(self.watched.teams);
        let mut after: Option<String> = None;
        let mut read: Vec<Listed> = Vec::new();
        let mut lacks = Lacks::default();
        // Also those that GitHub left out.
        let mut count = 0;
        loop {
            *pages += 1;
            let variables =
                json!({"owner": owner, "name": name, "first": PER_PAGE, "after": after});
            let found = self.ask::<prs::Answer<WithList>>(question, variables);
            let (answer, missing) = found.await?.split();
            let WithList {
                about,
                pull_requests: list,
            } = answer.repository;
            count += list.nodes.len();
            let is_empty = list.nodes.is_empty();
            for (index, node) in list.nodes.into_iter().enumerate() {
                let path = format!("repository.pullRequests.nodes.{index}");
                if let Some(node) = node {
                    let right = about.right();
                    read.push(Listed::new(repo, right, node, missing.as_ref(), &path));
                } else {
                    let why = prs::denied(missing.as_ref(), &path);
                    lacks.some(why.first().map(|denied| denied.why.to_string()));
                }
            }
            if matches!(missing, Some(Missing::Items)) {
                lacks.some(None);
            }
            self.abouts.insert(repo.into(), about);
            if !list.page_info.has_next_page {
                break;
            }
            if count >= MOST_PRS {
                lacks.has_more = true;
                break;
            }
            let next = list.page_info.end_cursor;
            let next = next.filter(|next| !is_empty && after.as_ref() != Some(next));
            if next.is_none() {
                // There are more, but GitHub doesn't say how to get them.
                lacks.some(None);
                break;
            }
            after = next;
        }
        read.truncate(MOST_PRS);
        // One that was also read by itself is older than the list by now.
        let is_older = |pr: &Listed| read.iter().any(|new| new.id == pr.id);
        self.listed.retain(|pr| !is_older(pr));
        self.listed.extend(read);
        self.read.insert(repo.into());
        Ok(lacks)
    }

    fn fetched(self, ask: &GitHubAsk, prs: Vec<Pr>) -> GitHubFetched {
        let is_named = !(ask.changed.is_empty() && ask.runs.is_empty());
        let is_empty = self.read.is_empty() && prs.is_empty() && self.read_runs_of.is_empty();
        let has_data = ask.whole || is_named || !is_empty;
        let now = Timestamp::now();
        let mut missing = Vec::new();
        let mut repos = Vec::new();
        for id in &self.watched.repos {
            if !self.read.contains(id) {
                missing.push(GitHubPart::Prs(id.clone()));
            }
            if !self.read_runs_of.contains(id) {
                missing.push(GitHubPart::Runs(id.clone()));
            }
            let about = self.abouts.get(id).cloned().unwrap_or_default();
            repos.push(Repo {
                id: id.clone(),
                default_branch: about.default_branch(),
                right: about.right(),
                // Of what isn't missing.
                synced_at: Some(now),
                knows_prs: self.read.contains(id),
                quick_environments: Vec::new(),
            });
        }
        let data = GitHubData {
            me: Some(self.on.me().clone()),
            repos,
            prs,
            runs: self.runs,
        };
        GitHubFetched {
            data: has_data.then_some(data),
            missing: if has_data { missing } else { Vec::new() },
            cut: self.cut,
            gone: self.gone,
            problems: self.problems,
        }
    }
}

fn is_not_found(missing: Option<&Missing>, path: &str) -> bool {
    let Some(Missing::Denied(denied)) = missing else {
        return false;
    };
    let is_it = |x: &super::found::Denied| x.path == path && x.why == Failed::NotFound;
    denied.iter().any(is_it)
}

#[cfg(test)]
pub(super) mod tests;
