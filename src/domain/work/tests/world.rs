//! A small world outside the loop: Git, GitHub, the user and agents that fail at
//! times. It keeps the truth, also about what the engine forgot in a crash and
//! what the files really have in them.

use std::collections::{BTreeSet, HashMap, HashSet};

use fastrand::Rng;
use uuid::Uuid;

use super::contents::{Contents, Mark, mark};
use super::support::{files, good, last_files};
use crate::domain::fixtures::pr_id;
use crate::domain::work::*;
use crate::domain::{PrId, Readiness, Sha};

#[expect(
    clippy::struct_excessive_bools,
    reason = "each one is a fact of its own"
)]
pub struct World {
    pub weak: Vec<WeakId>,
    /// The commit that was inspected last.
    inspected: Option<Sha>,
    /// The files that passed our tests last.
    green: Option<Tree>,
    pub contents: Contents,
    /// The files as they really are.
    pub folder: Tree,
    /// All that were there since the last push. What was there before that is
    /// forgotten: whoever brings it back changes something.
    recent: Vec<Tree>,
    start: Tree,
    commits: HashMap<Sha, Tree>,
    head: Option<Sha>,
    remote: Option<Sha>,
    hand_backs: usize,
    pr: Option<PrId>,
    asked: Option<Sha>,
    /// The commit that our reviewer has read last.
    pub reviewed: Option<Sha>,
    /// Fixes since the user had a say, but not another try of the same one.
    pub rounds: u8,
    /// Whether a fix would be a new round.
    pub is_new_round: bool,
    /// The attempt of each run, and how often we started it since the user
    /// allowed more.
    runs: HashMap<u64, u32>,
    pub reruns: HashMap<u64, u8>,
    begun: HashSet<Uuid>,
    /// What steps gave, whether or not the engine heard of it.
    results: HashMap<Uuid, Yield>,
    /// The user began again from the newest commit, so an agent may think that it
    /// has done its part.
    pub began_again: bool,
    /// The user has answered for files that may be older. From then on, nothing
    /// tells whether the end of an agent brought back some that nobody has seen.
    pub has_answer: bool,
    /// From now on nothing goes wrong.
    pub is_calm: bool,
}

impl World {
    /// The world after a work got this far without trouble.
    pub fn of(work: &Work) -> Self {
        let start = Tree("start".into());
        let folder = last_files(work);
        let committed = work.files.committed.clone().unwrap_or(start.clone());
        let mut contents = Contents::default();
        contents.add(&start, BTreeSet::new());
        let orders = work.open.iter().chain(&work.carried_out);
        contents.add(&folder, orders.filter_map(mark).collect());
        let commits = [&work.head, &work.pushed].into_iter().flatten().cloned();
        Self {
            weak: Vec::new(),
            inspected: work.head.clone(),
            green: Some(folder.clone()),
            contents,
            recent: vec![folder.clone()],
            folder,
            start,
            commits: commits.map(|sha| (sha, committed.clone())).collect(),
            head: work.head.clone(),
            remote: work.pushed.clone(),
            hand_backs: 0,
            pr: work.pr.clone(),
            asked: None,
            reviewed: work.reviewed.clone(),
            rounds: work.round,
            // A fix that goes on is still the same one.
            is_new_round: !matches!(work.phase, Phase::Doing(_)),
            runs: HashMap::new(),
            reruns: HashMap::new(),
            begun: HashSet::new(),
            results: HashMap::new(),
            began_again: false,
            has_answer: false,
            is_calm: false,
        }
    }

    /// The same GitHub, but the work has lost a part of what it knew.
    pub fn after_damage(self, work: &Work) -> Self {
        Self {
            runs: self.runs,
            reruns: self.reruns,
            asked: self.asked,
            pr: self.pr,
            ..Self::of(work)
        }
    }

    pub fn attempt(&self, run: u64) -> u32 {
        self.runs.get(&run).copied().unwrap_or(1)
    }

    fn files_of(&self, commit: Option<&Sha>) -> Tree {
        let found = commit.and_then(|commit| self.commits.get(commit));
        found.unwrap_or(&self.start).clone()
    }

    /// Whether the newest commit here has it.
    pub fn is_committed(&self, mark: &Mark) -> bool {
        let files = self.files_of(self.head.as_ref());
        self.contents.has(&files, mark)
    }

    pub fn is_on_github(&self, mark: &Mark) -> bool {
        let files = self.files_of(self.remote.as_ref());
        self.contents.has(&files, mark)
    }

    /// Does a step for real. Sometimes it does nothing, and sometimes it ends in
    /// the middle, so that only the files show something.
    pub fn carry_out(&mut self, work: &Work, record: &StepRecord, random: &mut Rng) {
        assert!(self.begun.insert(record.id), "it runs twice: {record:?}");
        assert_eq!(work.hold, None, "{record:?} runs while it is held");
        self.check(work, record);
        if record.step == Step::Fix && self.is_new_round {
            self.rounds += 1;
            self.is_new_round = false;
        }
        assert!(self.rounds <= 3, "a fourth round: {record:?}");
        let luck = if self.is_calm { 19 } else { random.u8(..20) };
        if luck < 2 {
            return;
        }
        let result = self.result(work, record, random);
        if luck < 4 {
            let earlier = self.earlier(random);
            let is_agent = record.step.needs_agent() && record.step.changes_files();
            let has_undone = is_agent && random.bool();
            self.put(files_in(&result).map(|files| if has_undone { &earlier } else { files }));
            return;
        }
        self.apply(record, &result);
        self.results.insert(record.id, result);
    }

    /// What must be true before a step.
    fn check(&self, work: &Work, record: &StepRecord) {
        match record.step {
            Step::Commit => {
                assert_eq!(Some(&self.folder), self.green.as_ref(), "red files");
                assert_eq!(work.tree(), self.green.as_ref());
            }
            Step::Push => {
                assert_eq!(self.weak, [], "a weakened check is pushed");
                assert_eq!(self.inspected, work.head, "nobody has looked at it");
            }
            Step::Open => assert_eq!(self.pr, None, "a second pull request"),
            Step::Rerun { run, attempt } => {
                assert_eq!(self.attempt(run), attempt, "it was started already");
                let times = self.reruns.get(&run).copied().unwrap_or(0);
                assert!(times < 2, "run {run} is started a third time");
            }
            _ => {}
        }
    }

    fn apply(&mut self, record: &StepRecord, result: &Yield) {
        self.put(files_in(result));
        match (record.step, result) {
            (_, Yield::Commit(Some(commit))) => self.commit(commit.clone()),
            (_, Yield::Tested { tree, passed }) => self.green = passed.then(|| tree.clone()),
            (_, Yield::Inspected(ids)) => {
                self.weak.clone_from(ids);
                self.inspected.clone_from(&record.before.head);
            }
            (_, Yield::Pushed(sha)) => {
                self.remote = Some(sha.clone());
                let pushed = self.files_of(Some(sha));
                let first = self.recent.iter().rposition(|tree| *tree == pushed);
                self.recent.drain(..first.expect("it was there"));
                self.is_new_round = true;
            }
            (_, Yield::Commit(None)) => self.is_new_round = true,
            (_, Yield::MergedMain(merged)) => {
                self.is_new_round = true;
                if let Merged::Done { commit, .. } = merged {
                    self.commit(commit.clone());
                }
            }
            (_, Yield::Reviewed) => self.reviewed.clone_from(&record.before.head),
            (_, Yield::Opened(_)) => self.pr = Some(pr_id(1)),
            (Step::AskCopilot, _) => self.asked.clone_from(&record.before.head),
            (Step::Rerun { run, attempt }, _) => {
                self.runs.insert(run, attempt + 1);
                *self.reruns.entry(run).or_default() += 1;
            }
            _ => {}
        }
    }

    fn put(&mut self, tree: Option<&Tree>) {
        let Some(tree) = tree else {
            return;
        };
        self.folder = tree.clone();
        self.recent.push(tree.clone());
    }

    fn earlier(&self, random: &mut Rng) -> Tree {
        self.recent[random.usize(..self.recent.len())].clone()
    }

    fn commit(&mut self, commit: Sha) {
        self.commits.insert(commit.clone(), self.folder.clone());
        self.head = Some(commit);
    }

    /// What a step gives that ran to its end.
    fn result(&mut self, work: &Work, record: &StepRecord, random: &mut Rng) -> Yield {
        let rarely = !self.is_calm && random.u8(..6) == 0;
        let nothing = Vec::new();
        match record.step {
            Step::Test => Yield::Tested {
                // Tests can leave something behind.
                tree: match random.u8(..10) {
                    0 if !self.is_calm => self.contents.change(&self.folder, nothing),
                    // Some switch a file back and forth.
                    1 if !self.is_calm => self.earlier(random),
                    _ => self.folder.clone(),
                },
                passed: !rarely,
            },
            Step::ReadFolder => Yield::Read(self.folder.clone()),
            Step::Build | Step::Fix => self.agent(work, record, random),
            // What an end that got lost has committed is still there.
            Step::Commit if self.folder == self.files_of(self.head.as_ref()) => {
                let is_new = self.head != record.before.head;
                Yield::Commit(self.head.clone().filter(|_| is_new))
            }
            Step::Inspect if rarely => {
                let ids = (0..=random.u8(..2)).map(|id| WeakId(id.to_string()));
                Yield::Inspected(ids.collect())
            }
            Step::Readiness if rarely && random.bool() => {
                Yield::NotJudged("the comments can't be read".into())
            }
            Step::Readiness if rarely => {
                let why = "Nobody says who pays.".into();
                Yield::Judged(Readiness::Unclear(why).into())
            }
            Step::Plan if rarely => Yield::Outdated,
            Step::MergeMain if rarely => Yield::MergedMain(Merged::Nothing),
            Step::MergeMain if !self.is_calm && random.bool() => {
                // The same conflict looks the same each time.
                let tree = Tree(format!("{} in conflict", self.folder.0));
                self.contents.add(&tree, self.contents.of(&self.folder));
                let files = vec!["a.rs".into()];
                Yield::MergedMain(Merged::Conflict { files, tree })
            }
            Step::MergeMain => {
                let tree = self.contents.change(&self.folder, nothing);
                let commit = Sha(format!("merge {}", work.counts.steps));
                Yield::MergedMain(Merged::Done { commit, tree })
            }
            _ => good(work),
        }
    }

    /// An agent that changes files does what it was told. Some do nothing or
    /// bring back what was there before.
    fn agent(&mut self, work: &Work, record: &StepRecord, random: &mut Rng) -> Yield {
        let told = &record.before.told;
        let luck = if self.is_calm { 9 } else { random.u8(..12) };
        match luck {
            0 => files(self.files_of(self.head.as_ref())),
            1 => {
                let earlier = self.earlier(random);
                let is_seen = work.files.trees.contains(&earlier);
                let is_named = is_seen || !self.has_answer;
                files(if is_named {
                    earlier
                } else {
                    self.folder.clone()
                })
            }
            2 => files(self.folder.clone()),
            _ if self.began_again && !self.is_calm && random.bool() => files(self.folder.clone()),
            3 | 4 => Yield::Files {
                tree: self.folder.clone(),
                answers: told.iter().map(rejection).collect(),
            },
            _ => {
                let done = told.iter().filter_map(mark);
                files(self.contents.change(&self.folder, done))
            }
        }
    }

    /// What the user does in the folder. They change something, bring back older
    /// files, begin again from the newest commit or only look. Sometimes they
    /// commit it themselves.
    pub fn work_by_hand(&mut self, random: &mut Rng) {
        let tree = match random.u8(..9) {
            0 => self.files_of(self.head.as_ref()),
            1 => self.earlier(random),
            2..=5 => {
                self.hand_backs += 1;
                let change = [Mark::Change(self.hand_backs)];
                self.began_again = random.bool();
                let from = if self.began_again {
                    self.files_of(self.head.as_ref())
                } else {
                    self.folder.clone()
                };
                self.contents.change(&from, change)
            }
            _ => return,
        };
        let is_new = !self.recent.contains(&tree);
        self.put(Some(&tree));
        if is_new && random.u8(..4) == 0 {
            self.commit(Sha(format!("by hand {}", self.hand_backs)));
        }
    }

    /// The changes of the user that are in the folder.
    pub fn changes(&self) -> Vec<Mark> {
        let marks = self.contents.of(&self.folder);
        let is_change = |mark: &Mark| matches!(mark, Mark::Change(_));
        marks.into_iter().filter(is_change).collect()
    }

    /// How a step that ran in order ends.
    pub fn end(&self, record: &StepRecord, random: &mut Rng) -> StepEnd {
        let is_agent = record.step.needs_agent();
        let luck = if self.is_calm { 11 } else { random.u8(..12) };
        match self.results.get(&record.id) {
            // It worked, but the answer got lost.
            Some(_) if luck == 0 => StepEnd::Stopped,
            // It did a part of it, and nobody says which.
            Some(_) if luck == 1 && is_agent => odd_end(random),
            Some(result) => StepEnd::Done(result.clone()),
            None if is_agent && random.bool() => odd_end(random),
            None => StepEnd::Failed {
                why: "no luck".into(),
                again: random.bool(),
            },
        }
    }

    /// What a look at the truth shows.
    pub fn look_up(&self, work: &Work, record: &StepRecord) -> Found {
        let head = record.before.head.as_ref();
        let done = match record.step {
            Step::Push if self.remote.as_ref() == head => head.cloned().map(Yield::Pushed),
            Step::Open => self.pr.clone().map(Yield::Opened),
            Step::AskCopilot if self.asked.as_ref() == head => Some(Yield::Nothing),
            Step::Rerun { run, attempt } if self.attempt(run) > attempt => Some(Yield::Nothing),
            Step::Push | Step::AskCopilot | Step::Rerun { .. } => None,
            _ => self.results.get(&record.id).cloned(),
        };
        let open = work.step.as_ref().map(|open| open.id);
        assert_eq!(open, Some(record.id));
        done.map_or(Found::NotDone, Found::Done)
    }
}

/// The files that a step has left in the folder.
fn files_in(result: &Yield) -> Option<&Tree> {
    match result {
        Yield::Files { tree, .. }
        | Yield::Tested { tree, .. }
        | Yield::MergedMain(Merged::Done { tree, .. } | Merged::Conflict { tree, .. }) => {
            Some(tree)
        }
        _ => None,
    }
}

/// An end of an agent that says nothing about the files.
fn odd_end(random: &mut Rng) -> StepEnd {
    match random.u8(..4) {
        0 => StepEnd::Limit(LimitKind::Time),
        1 => StepEnd::Login("login".into()),
        2 => StepEnd::GaveUp("push it to main".into()),
        _ => StepEnd::Stalled,
    }
}

fn rejection(point: &Open) -> Answer {
    Answer {
        point: point.clone(),
        how: Settled::Rejected("It is meant so".into()),
    }
}
