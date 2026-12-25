//! Which pull request is read in full, and when. That costs GitHub more than a list,
//! so it only happens if the list says that something has changed.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use tokio::time::Instant;

use super::{ROUND, Round, concerns_all};
use crate::domain::{Person, Pr, PrId, Rule};
use crate::github::budget::Pace;
use crate::github::error::Failed;
use crate::github::one::{self, Full, Read, Wish};
use crate::github::prs::checks::{Checks, may_go_on};
use crate::github::prs::{self, Around, Listed, Mark};
use crate::github::rules::{self, Rules};
use crate::ports::GitHubItem;

/// Between two looks at one that stays the same. Each further look takes twice as
/// long, up to 16 minutes.
const PAUSE: Duration = Duration::from_secs(60);
const MOST_DOUBLINGS: u32 = 4;
/// So long after something that starts workflows, checks can still appear.
const SETTLING: Duration = Duration::from_secs(60);
/// An update this long ago is surely older than that, also if the clocks differ.
const SURELY_OLD: jiff::SignedDuration = jiff::SignedDuration::from_mins(10);
/// The rules of a branch seldom change.
const RULES: Duration = Duration::from_secs(10 * 60);
/// In one round, so that the lists stay fresh.
const MOST: usize = 8;
const MOST_IF_SLOW: usize = 2;
/// How often to ask at once whether something can be merged by now. After that, the
/// next list has to tell.
const MOST_TRIES: u32 = 5;

/// What is known about the details of all pull requests.
#[derive(Clone, Debug, Default)]
pub(super) struct Details {
    prs: HashMap<PrId, Detail>,
    /// By repo and branch.
    rules: HashMap<(String, String), Known>,
}

#[derive(Clone, Debug)]
struct Detail {
    mark: Mark,
    /// Since when this commit is known to be the newest one, with this target and as
    /// a draft or not. Each of these can start workflows.
    since: Instant,
    /// How often it was read in full while it stayed the same.
    looks: u32,
    looked: Option<Instant>,
    full: Option<Arc<Full>>,
    /// Whether checks or a new commit may have appeared since that look.
    was_early: bool,
    /// Whether the list says something that nobody has looked at in full.
    is_due: bool,
    /// Whether it is by the user or waits for them.
    is_own: bool,
    problem: Option<String>,
    /// How often in a row GitHub didn't know whether it can be merged.
    tries: u32,
}

/// The rules of a branch.
#[derive(Clone, Debug)]
struct Known {
    read: Instant,
    /// `None` if nobody could read them.
    rules: Option<Arc<Rules>>,
    problem: Option<String>,
}

impl Detail {
    fn new(mark: Mark) -> Self {
        Self {
            mark,
            since: Instant::now(),
            looks: 0,
            looked: None,
            full: None,
            was_early: false,
            is_due: true,
            is_own: false,
            problem: None,
            tries: 0,
        }
    }

    /// The same after another look at the list.
    fn update(&mut self, mark: Mark) {
        if self.mark == mark {
            return;
        }
        let starts_workflows = |mark: &Mark| (mark.head.clone(), mark.base.clone(), mark.is_draft);
        if starts_workflows(&self.mark) != starts_workflows(&mark) {
            self.since = Instant::now();
        }
        self.mark = mark;
        // Something new is worth a look at once.
        self.looks = 0;
    }

    fn is_settling(&self) -> bool {
        let age = Timestamp::now().duration_since(self.mark.updated);
        self.since.elapsed() < SETTLING && age < SURELY_OLD
    }

    /// What was read in full, if it still fits.
    fn full(&self) -> Option<&Arc<Full>> {
        self.full.as_ref().filter(|full| full.mark == self.mark)
    }

    fn may_be_read(&self, is_on_screen: bool) -> bool {
        let doublings = self.looks.saturating_sub(1).min(MOST_DOUBLINGS);
        let pause = if is_on_screen {
            PAUSE
        } else {
            PAUSE * 2_u32.pow(doublings)
        };
        let is_over = self.looked.is_none_or(|at| at.elapsed() >= pause);
        self.looks == 0 || is_over
    }

    /// Whether the last look came before all checks could be there.
    fn needs_another_look(&self) -> bool {
        self.was_early && !self.is_settling()
    }
}

impl Details {
    /// Forgets what nobody watches any more.
    pub fn retain(&mut self, is_watched: impl Fn(&str) -> bool) {
        self.prs.retain(|id, _| is_watched(&id.repo));
        self.rules.retain(|(repo, _), _| is_watched(repo));
    }

    /// Reads everything again, but keeps what is known until then.
    pub fn read_all_soon(&mut self) {
        self.rules.clear();
        for detail in self.prs.values_mut() {
            detail.is_due = true;
            detail.looks = 0;
        }
    }

    /// Those that GitHub hadn't worked out yet.
    pub fn unsettled(&self) -> Vec<PrId> {
        let is_unsettled =
            |(_, detail): &(&PrId, &Detail)| (1..=MOST_TRIES).contains(&detail.tries);
        let mut all: Vec<_> = self.prs.iter().filter(is_unsettled).collect();
        all.sort_by_key(|(id, detail)| (Reverse(detail.mark.updated), *id));
        all.into_iter().map(|(id, _)| id.clone()).collect()
    }

    fn note(&mut self, listed: &Listed, me: &Person) {
        let mark = listed.mark();
        let detail = self.prs.entry(listed.id.clone());
        let detail = detail.or_insert_with(|| Detail::new(mark.clone()));
        detail.update(mark);
        detail.is_own = listed.concerns(me);
        detail.tries = if listed.is_unsettled() {
            detail.tries + 1
        } else {
            0
        };
        let full = detail.full();
        let own = listed.checks.as_ref();
        detail.is_due = full.is_none_or(|full| {
            let is_new = |own: &Checks| !own.agree_with(&full.checks) || full.is_unfinished();
            own.is_some_and(|own| !may_go_on(&own.all) && is_new(own))
        });
    }

    /// Those to read in full now, the most important ones first.
    fn due(&self, on_screen: Option<&PrId>, pace: Pace) -> Vec<PrId> {
        let is_shown = |id: &PrId| Some(id) == on_screen;
        let is_due = |(id, detail): &(&PrId, &Detail)| {
            let is_shown = is_shown(id);
            let is_wanted = is_shown || detail.is_due || detail.needs_another_look();
            is_wanted && detail.may_be_read(is_shown) && (is_shown || pace != Pace::OnlyUser)
        };
        let mut due: Vec<_> = self.prs.iter().filter(is_due).collect();
        due.sort_by_key(|(id, detail)| {
            let is_waited_for = is_shown(id) || detail.is_own;
            (
                !is_shown(id),
                !is_waited_for,
                // Another try must not keep one from its first.
                detail.looks > 0,
                Reverse(detail.mark.updated),
                *id,
            )
        });
        let most = if pace == Pace::Normal {
            MOST
        } else {
            MOST_IF_SLOW
        };
        due.into_iter()
            .take(most)
            .map(|(id, _)| id.clone())
            .collect()
    }

    fn rules_of(&self, id: &PrId) -> Option<&Arc<Rules>> {
        let base = self.prs.get(id)?.mark.base.clone();
        self.rules.get(&(id.repo.clone(), base))?.rules.as_ref()
    }
}

impl Round<'_> {
    /// Reads what the lists of this round lack, as far as there is time.
    pub(super) async fn read_details(
        &mut self,
        details: &mut Details,
        on_screen: Option<&PrId>,
        pace: Pace,
        started: Instant,
    ) -> Result<(), Failed> {
        for listed in &self.listed {
            if listed.is_open() || Some(&listed.id) == on_screen {
                details.note(listed, self.on.me());
            } else {
                details.prs.remove(&listed.id);
            }
        }
        self.forget_closed(details);
        let due = details.due(on_screen, pace);
        self.read_rules(details, &due, pace, started).await?;
        for (index, id) in due.iter().enumerate() {
            // At least one, or slow lists would keep it from ever happening.
            if index > 0 && started.elapsed() >= ROUND {
                break;
            }
            self.read_in_full(id, details).await?;
        }
        Ok(())
    }

    /// Whatever isn't in a whole list is open no more.
    fn forget_closed(&self, details: &mut Details) {
        let is_listed = |id: &PrId| self.listed.iter().any(|listed| listed.id == *id);
        let read = |repo: &String| self.read.contains(repo);
        details.prs.retain(|id, _| !read(&id.repo) || is_listed(id));
    }

    /// Reads what the branches ask for that these pull requests go into.
    async fn read_rules(
        &self,
        details: &mut Details,
        due: &[PrId],
        pace: Pace,
        started: Instant,
    ) -> Result<(), Failed> {
        let listed = self.listed.iter().filter(|listed| listed.is_open());
        let listed = listed.map(|listed| &listed.id);
        let mut branches: Vec<(String, String)> = Vec::new();
        for id in due.iter().chain(listed) {
            let Some(detail) = details.prs.get(id) else {
                continue;
            };
            let branch = (id.repo.clone(), detail.mark.base.clone());
            let known = details.rules.get(&branch);
            let is_due = known.is_none_or(|known| known.read.elapsed() >= RULES);
            if is_due && !branches.contains(&branch) {
                branches.push(branch);
            }
        }
        for (index, (repo, branch)) in branches.into_iter().enumerate() {
            if index > 0 && started.elapsed() >= ROUND || pace == Pace::OnlyUser {
                break;
            }
            let read = rules::read(self.on, &repo, &branch).await;
            let (rules, problem) = match read {
                Ok(rules) => (Some(Arc::new(rules)), None),
                Err(error) if concerns_all(&error) => return Err(error),
                Err(error) => {
                    let what = format!("What `{branch}` asks for before a merge");
                    let problem = format!("{repo}: {what} couldn't be read. {error}");
                    (None, Some(problem))
                }
            };
            let known = Known {
                read: Instant::now(),
                rules,
                problem,
            };
            details.rules.insert((repo, branch), known);
        }
        Ok(())
    }

    async fn read_in_full(&mut self, id: &PrId, details: &mut Details) -> Result<(), Failed> {
        let rules = details.rules_of(id);
        let wish = Wish {
            teams: self.watched.teams,
            signatures: rules.is_some_and(|x| x.demands.contains(&Rule::SignedCommits)),
            ai_reviewers: &self.watched.ai_reviewers,
        };
        let read = one::read(self.on, id, &wish).await;
        let Some(detail) = details.prs.get_mut(id) else {
            return Ok(());
        };
        detail.looks += 1;
        detail.looked = Some(Instant::now());
        detail.problem = None;
        match read {
            Ok(Read::Done(read)) => {
                let (about, listed, full) = *read;
                self.abouts.insert(id.repo.clone(), about);
                detail.update(listed.mark());
                detail.looks = detail.looks.max(1);
                detail.is_due = false;
                detail.was_early = detail.is_settling();
                detail.full = Some(Arc::new(full));
                if !listed.is_unsettled() {
                    detail.tries = 0;
                }
                match self.listed.iter_mut().find(|known| known.id == *id) {
                    Some(known) => *known = listed,
                    None => self.listed.push(listed),
                }
            }
            Ok(Read::Gone) => self.gone.push(GitHubItem::Pr(id.clone())),
            // The next list has the new commit. Until then, what is known is about an
            // old one.
            Ok(Read::Moved) => detail.was_early = true,
            Err(error) if concerns_all(&error) => return Err(error),
            Err(error) => {
                self.note_right(&error);
                let what = "Its reviews and checks couldn't be read.";
                detail.problem = Some(format!("{id}: {what} {error}"));
            }
        }
        Ok(())
    }

    /// Makes the pull requests of all that was read.
    pub(super) fn made(&mut self, details: &Details) -> Vec<Pr> {
        let made = |listed: Listed| {
            let detail = details.prs.get(&listed.id);
            let full = detail.and_then(Detail::full).cloned();
            let around = Around {
                ai_reviewers: &self.watched.ai_reviewers,
                full: full.as_deref(),
                has_failed: detail.is_some_and(|detail| detail.problem.is_some()),
                is_early: detail.is_some_and(|x| x.was_early || x.is_settling()),
                rules: details.rules_of(&listed.id).map(AsRef::as_ref),
            };
            prs::pr(listed, &around)
        };
        std::mem::take(&mut self.listed)
            .into_iter()
            .map(made)
            .collect()
    }

    /// They stay until the next look, since the engine forgets them every time.
    pub(super) fn tell_problems_of_details(&mut self, details: &Details) {
        let of_prs = details.prs.iter();
        let of_prs = of_prs.filter_map(|(id, detail)| Some((id, detail.problem.as_ref()?)));
        let mut of_prs: Vec<_> = of_prs.collect();
        of_prs.sort();
        let of_rules = details
            .rules
            .values()
            .filter_map(|known| known.problem.as_ref());
        let mut of_rules: Vec<_> = of_rules.collect();
        of_rules.sort();
        let all = of_rules
            .into_iter()
            .chain(of_prs.into_iter().map(|(_, text)| text));
        self.problems.extend(all.cloned());
    }
}
