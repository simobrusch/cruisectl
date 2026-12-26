//! What GitHub has, as far as anybody knows: the last answer, and older data for
//! what it lacks.

mod ages;
mod names;
mod plans;
mod runs;

use std::collections::{HashMap, HashSet};
use std::mem;

use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use self::ages::Ages;
use self::names::{Names, name};
use self::plans::Plans;
use super::parts::once;
use crate::domain::{
    Content, ItemRef, MergePlan, OwnAnswer, Pr, PrId, RemarkId, Repeat, Repo, RepoRight, Run,
    Subject, ThreadId,
};
use crate::ports::{GitHubAsk, GitHubData, GitHubFetched, GitHubItem, GitHubPart, PortError};

/// How long a merged or closed pull request stays, and a run that is over and may
/// just be too old for the list.
const KEPT: SignedDuration = SignedDuration::from_hours(14 * 24);
const NO_DATA: &str = "GitHub sent no data. Sync again.";

#[derive(Default)]
pub struct Hub {
    /// As GitHub told it, without the user's answers.
    pub data: GitHubData,
    /// Who is logged in, as far as an answer has told since the last login. A
    /// saved name may be of an older one.
    pub me_now: Option<String>,
    /// Whether the last answer was taken, so that "nothing changed" is about it.
    has_answer: bool,
    /// What to ask for by name.
    names: Names,
    /// How old each part of the data is.
    ages: Ages,
    /// What each client has in front of it, the newest last.
    clients: Vec<(Uuid, Option<ItemRef>)>,
    /// What the user said to remarks, which GitHub doesn't know.
    answers: HashMap<(PrId, RemarkId), OwnAnswer>,
    /// What was read for merges.
    plans: Plans,
}

impl Hub {
    pub fn of_saved(data: GitHubData) -> Self {
        Self {
            data,
            ..Self::default()
        }
    }

    /// The client is there, and shows this.
    pub fn show(&mut self, client: Uuid, item: Option<ItemRef>) {
        self.forget_client(client);
        self.clients.push((client, item));
    }

    pub fn forget_client(&mut self, client: Uuid) {
        self.clients.retain(|(known, _)| *known != client);
    }

    /// Nobody knows any more who is logged in, so the next fetch asks for all.
    pub fn login_changed(&mut self) {
        self.me_now = None;
        self.plans.clear();
        self.has_answer = false;
    }

    /// The user logged out. What they said here themselves stays.
    pub fn empty(&mut self) {
        self.login_changed();
        self.data = GitHubData::default();
        self.names = Names::default();
        self.ages = Ages::default();
    }

    /// We changed this, so the next fetch asks for it by name.
    pub fn read_again(&mut self, item: GitHubItem) {
        self.names.want(item);
    }

    /// What the next fetch has to ask for. Until its answer is taken, it counts
    /// as lost.
    pub fn next_ask(&mut self, now: Timestamp) -> GitHubAsk {
        self.plans.fetch_begins();
        let (changed, mut runs) = self.names.next(now);
        let mut items = self.clients.iter().rev().map(|(_, item)| item);
        let on_screen = items.find_map(Option::clone);
        // The list may not reach down to it, and its ID alone doesn't name its repo.
        let shown = self.data.runs.iter();
        let shown = shown.filter(|run| on_screen == Some(ItemRef::Run(run.id)));
        let shown: Vec<_> = shown.map(name).filter(|x| !runs.contains(x)).collect();
        runs.extend(shown);
        GitHubAsk {
            watched: !self.clients.is_empty(),
            on_screen,
            changed,
            runs,
            whole: !mem::replace(&mut self.has_answer, false),
        }
    }

    /// Takes the answer to this question, and returns what went wrong.
    pub fn take(
        &mut self,
        ask: &GitHubAsk,
        fetched: GitHubFetched,
        now: Timestamp,
    ) -> Result<Vec<String>, PortError> {
        let before = self.plans.before(&self.data.prs);
        match &fetched.data {
            Some(data) => {
                let me = data.me.as_ref().map(|me| me.id.clone());
                let old = mem::take(&mut self.data);
                let old = if is_of_other_person(&old, data) {
                    self.ages = Ages::default();
                    self.plans.clear();
                    GitHubData::default()
                } else {
                    old
                };
                self.ages.take(&fetched, data, &old.repos);
                self.data = whole(&fetched, data, old, now);
                self.ages.show(&mut self.data.repos);
                self.names.take(&fetched, data, &self.data, now);
                self.me_now = me.or(self.me_now.take());
            }
            None if ask.whole => return Err(PortError::Other(NO_DATA.into())),
            None => self.unchanged(ask, &fetched.gone, now),
        }
        self.plans.fetched(&before, &self.data.prs);
        self.has_answer = true;
        Ok(fetched.problems)
    }

    /// Somebody begins to read a plan for a merge. [`Hub::keep_plan`] wants the number.
    pub fn begins_look(&mut self) -> u64 {
        self.plans.begins()
    }

    pub fn keep_plan(&mut self, id: &PrId, plan: &MergePlan, since: u64) {
        self.plans.keep(id, plan, since);
    }

    /// The pull request, as it is shown, with what was read for its merge. If nobody knows
    /// which of them is newer, it has what speaks against it in either.
    #[must_use]
    pub fn with_plan(&self, pr: Pr) -> Pr {
        let Some((plan, is_alone)) = self.plans.of(&pr.id) else {
            return pr;
        };
        let at = Subject::MergePlan(pr.id.clone());
        let Content::MergePlan(plan) = self.with_answers(&at, Content::MergePlan(plan.clone()))
        else {
            return pr;
        };
        if plan.head != pr.head {
            return pr;
        }
        let (clean, merge) = if is_alone {
            (plan.clean, plan.merge)
        } else {
            (
                plan.clean.and(&pr.clean, &pr.head),
                plan.merge.and(&pr.merge),
            )
        };
        Pr { clean, merge, ..pr }
    }

    /// Nothing is new but that these are gone.
    fn unchanged(&mut self, ask: &GitHubAsk, gone: &[GitHubItem], now: Timestamp) {
        let prs = ask.changed.iter().cloned().map(GitHubItem::Pr);
        let runs = ask.runs.iter().cloned().map(GitHubItem::Run);
        self.names.unchanged(prs.chain(runs), now);
        self.names.forget(gone);
        let is_gone = |item: GitHubItem| gone.contains(&item);
        self.data
            .prs
            .retain(|pr| !is_gone(GitHubItem::Pr(pr.id.clone())));
        self.data
            .runs
            .retain(|run| !is_gone(GitHubItem::Run(name(run))));
    }

    pub fn load_answers(&mut self, answers: impl IntoIterator<Item = (PrId, RemarkId, OwnAnswer)>) {
        let answers = answers.into_iter();
        self.answers
            .extend(answers.map(|(pr, remark, answer)| ((pr, remark), answer)));
    }

    pub fn forget_answer(&mut self, pr: &PrId, remark: &RemarkId) {
        self.answers.remove(&(pr.clone(), remark.clone()));
    }

    /// The user has resolved this thread after they saw these remarks, or has opened
    /// it again.
    pub fn turn_thread(&mut self, id: &PrId, thread: &ThreadId, resolved: bool, seen: &[RemarkId]) {
        let mut prs = self.data.prs.iter_mut();
        let Some(pr) = prs.find(|pr| pr.id == *id) else {
            return;
        };
        if resolved {
            pr.resolve(thread, seen);
        } else {
            pr.reopen(thread);
        }
    }

    /// Whether GitHub showed this thread as resolved, `None` if it wasn't read.
    pub fn is_resolved(&self, id: &PrId, thread: &ThreadId) -> Option<bool> {
        let mut prs = self.data.prs.iter();
        prs.find(|pr| pr.id == *id)?.is_resolved(thread)
    }

    /// When the user said something here about this remark.
    pub fn answered_at(&self, pr: &PrId, remark: &RemarkId) -> Option<Timestamp> {
        let answer = self.answers.get(&(pr.clone(), remark.clone()))?;
        Some(answer.at)
    }

    /// Whether a person wrote this remark, as far as anybody knows.
    pub fn is_of_person(&self, pr: &PrId, remark: &RemarkId) -> bool {
        let mut prs = self.data.prs.iter();
        let remarks = prs.find(|known| known.id == *pr);
        let mut remarks = remarks
            .and_then(|pr| pr.remarks.as_ref())
            .into_iter()
            .flatten();
        remarks.any(|known| known.id == *remark && !known.from_ai)
    }

    /// This remark and all that it repeats: what the user said to one of them can be
    /// what counts for it.
    pub fn same_as(&self, pr: &PrId, remark: &RemarkId) -> Vec<RemarkId> {
        let mut prs = self.data.prs.iter();
        let repeats = prs.find(|known| known.id == *pr).map(|pr| &pr.repeats);
        let mut repeats = repeats.into_iter().flatten();
        let earlier = repeats.find(|repeat| repeat.remark.id == *remark);
        let earlier = earlier.into_iter().flat_map(|repeat| &repeat.of);
        let earlier = earlier.map(|old| old.id.clone());
        [remark.clone()].into_iter().chain(earlier).collect()
    }

    fn answer_to<'a>(&'a self, pr: &PrId) -> impl Fn(&RemarkId) -> Option<&'a OwnAnswer> + use<'a> {
        let pr = pr.clone();
        move |remark| self.answers.get(&(pr.clone(), remark.clone()))
    }

    /// What counts for the remarks that only repeat a rejected one.
    fn answers_to_repeats(&self, pr: &Pr) -> HashMap<RemarkId, OwnAnswer> {
        let own = self.answer_to(&pr.id);
        let answered = |repeat: &Repeat| Some((repeat.remark.id.clone(), repeat.answer(&own)?));
        pr.repeats.iter().filter_map(answered).collect()
    }

    /// The pull requests with what the user said to the remarks.
    pub fn shown_prs(&self) -> Vec<Pr> {
        let shown = |pr: &Pr| {
            let pr = pr.clone().with_later_remarks();
            let repeated = self.answers_to_repeats(&pr);
            let own = self.answer_to(&pr.id);
            let pr = pr.with_answers(|remark| own(remark).or_else(|| repeated.get(remark)));
            Pr {
                repeats: Vec::new(),
                ..pr
            }
        };
        self.data.prs.iter().map(shown).collect()
    }

    /// The same for something that somebody looks at.
    pub fn with_answers(&self, at: &Subject, content: Content) -> Content {
        let (Subject::Talk(id) | Subject::MergePlan(id)) = at else {
            return content;
        };
        let Some(pr) = self.data.prs.iter().find(|pr| pr.id == *id) else {
            return content;
        };
        let repeated = self.answers_to_repeats(pr);
        let own = self.answer_to(id);
        let answer_to = |remark: &RemarkId| own(remark).or_else(|| repeated.get(remark));
        match content {
            Content::Talk(talk) => {
                let talk = talk.with_later_remarks(&pr.resolved);
                Content::Talk(talk.with_answers(&pr.head, answer_to))
            }
            Content::MergePlan(plan) => {
                // It was read just now, so it can know more than the list.
                let read = Pr {
                    head: plan.head.clone(),
                    clean: plan.clean,
                    remarks: plan.remarks,
                    ..pr.clone()
                };
                let read = read.remembering(Some(pr)).with_later_remarks();
                let read = read.with_answers(answer_to);
                Content::MergePlan(MergePlan {
                    clean: read.clean,
                    remarks: read.remarks,
                    ..plan
                })
            }
            other => other,
        }
    }
}

fn is_of_other_person(old: &GitHubData, new: &GitHubData) -> bool {
    let ids = old.me.as_ref().zip(new.me.as_ref());
    ids.is_some_and(|(old, new)| old.id != new.id)
}

/// The new data with the old one for all that is missing.
fn whole(fetched: &GitHubFetched, new: &GitHubData, old: GitHubData, now: Timestamp) -> GitHubData {
    let lacks = |part: GitHubPart| fetched.missing.contains(&part);
    let is_gone = |item: GitHubItem| fetched.gone.contains(&item);
    let is_missing =
        |id: &str| lacks(GitHubPart::Prs(id.into())) || lacks(GitHubPart::Runs(id.into()));

    let of_old = |repo: Repo| {
        let known = old.repos.iter().find(|known| known.id == repo.id);
        match known.filter(|_| is_missing(&repo.id)) {
            Some(known) => with_old(repo, known),
            None => repo,
        }
    };
    let read: HashSet<&str> = new.repos.iter().map(|repo| repo.id.as_str()).collect();
    let kept = old.repos.iter();
    let kept = kept.filter(|repo| !read.contains(repo.id.as_str()) && is_missing(&repo.id));
    let repos = once(new.repos.clone()).into_iter().map(of_old);
    let repos: Vec<Repo> = repos.chain(kept.cloned()).collect();
    let is_watched = |id: &str| repos.iter().any(|repo| repo.id == id);

    let read = runs::with_known_jobs(once(new.runs.clone()), &old.runs);
    let runs = kept_runs(fetched, new, old.runs, now);
    let runs = runs.into_iter();
    let runs = runs.filter(|run| is_watched(&run.repo) && !is_gone(GitHubItem::Run(name(run))));
    let mut runs: Vec<Run> = read.into_iter().chain(runs).collect();

    let read: HashSet<&PrId> = new.prs.iter().map(|pr| &pr.id).collect();
    let is_kept = |pr: &Pr| {
        !read.contains(&pr.id) && is_watched(&pr.id.repo) && !is_gone(GitHubItem::Pr(pr.id.clone()))
    };
    let with_memory = |pr: Pr| {
        let known = old.prs.iter().find(|known| known.id == pr.id);
        pr.remembering(known)
    };
    let new_prs: Vec<Pr> = once(new.prs.clone()).into_iter().map(with_memory).collect();
    let kept = old.prs.into_iter().filter(is_kept);
    let is_recent = |pr: &Pr| {
        let ended = pr.state.ended();
        ended.is_none_or(|at| now.duration_since(at) < KEPT)
    };
    let prs = new_prs.into_iter().chain(kept);
    let prs: Vec<Pr> = prs.filter(is_recent).collect();
    runs::link(&mut runs, &prs);
    GitHubData {
        me: new.me.clone().or(old.me),
        prs,
        repos,
        runs,
    }
}

/// A repo of which a part is missing, with what was known about it.
fn with_old(new: Repo, old: &Repo) -> Repo {
    Repo {
        default_branch: new.default_branch.or_else(|| old.default_branch.clone()),
        right: match new.right {
            RepoRight::Unknown => old.right,
            known => known,
        },
        knows_prs: new.knows_prs || old.knows_prs,
        ..new
    }
}

/// The old runs that the new list lacks for a reason that says nothing about them.
/// A cut list doesn't say where it ends: other runs than its own can be in the data.
fn kept_runs(fetched: &GitHubFetched, new: &GitHubData, old: Vec<Run>, now: Timestamp) -> Vec<Run> {
    let read: HashSet<u64> = new.runs.iter().map(|run| run.id).collect();
    let is_kept = |run: &Run| {
        let part = GitHubPart::Runs(run.repo.clone());
        let is_recent = run.state.may_go_on() || now.duration_since(run.at) < KEPT;
        let is_open = fetched.missing.contains(&part) || (fetched.cut.contains(&part) && is_recent);
        is_open && !read.contains(&run.id)
    };
    old.into_iter().filter(is_kept).collect()
}

#[cfg(test)]
mod tests;
