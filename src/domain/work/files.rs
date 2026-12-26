//! Which files the folder has, and which orders are done because of that.
//! 1. An order is open from the moment when the user gives it.
//! 2. An agent is told about it. By then it is known which files there are.
//! 3. If the agent changes files and comes to its end, the order is carried out,
//!    also if the change is of one before it that was cut short. If there is
//!    none, or files of before are back, the user is asked and may call it done.
//! 4. With the next push it is off the list.
//!
//! When older files are back, whoever did it, all that was carried out is open
//! again. A change of the user never carries out an order.

use serde::{Deserialize, Serialize};

use super::{Merged, Open, OrderId, Standstill, StepRecord, Tree, Work, Yield};

/// So many different files of one folder are remembered.
pub(super) const LONGEST_HISTORY: usize = 200;

/// The files of the folder since the last push.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Files {
    #[serde(default)]
    pub folder: Folder,
    /// The files that were there, one after the other. The first are those on
    /// GitHub, or those of the start. The last are the newest that are known.
    /// Files that are there twice in a row are those that the user has answered
    /// for, after a question whether they are older ones.
    #[serde(default)]
    pub trees: Vec<Tree>,
    /// The files of the newest commit.
    #[serde(default)]
    pub committed: Option<Tree>,
    /// The folder had files that aren't in the list. They are forgotten, or the
    /// user got the folder before anybody had looked at them.
    #[serde(default = "yes")]
    pub has_gap: bool,
}

/// Whether somebody knows the files that are in the folder now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Folder {
    /// They are the last ones of the list.
    Known,
    /// A step is changing them, or it was cut short. Only the end of the step or
    /// a look can tell.
    Unread {
        /// The orders that the agent was told about.
        #[serde(default)]
        told: Vec<OrderId>,
    },
    /// The user has the folder.
    Theirs {
        /// Whether the files were known when the user got it.
        #[serde(default)]
        was_known: bool,
    },
}

/// Files that are there now, compared with those before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Seen {
    Same,
    /// Also older ones that the user has answered for.
    New,
    Old,
    /// They may be some that aren't in the list.
    MaybeOld,
}

fn yes() -> bool {
    true
}

impl Default for Folder {
    fn default() -> Self {
        Self::Unread { told: Vec::new() }
    }
}

impl Files {
    /// Those of a folder that was just made.
    pub(super) fn of_start(tree: &Tree) -> Self {
        Self {
            folder: Folder::Known,
            trees: vec![tree.clone()],
            committed: Some(tree.clone()),
            has_gap: false,
        }
    }

    /// Those of a work whose saved files can't be read.
    pub(super) fn unknown() -> Self {
        Self {
            has_gap: true,
            ..Self::default()
        }
    }

    /// The files that are there now, if somebody knows them.
    pub fn now(&self) -> Option<&Tree> {
        self.trees
            .last()
            .filter(|_| matches!(self.folder, Folder::Known))
    }

    pub(super) fn is_unread(&self) -> bool {
        matches!(self.folder, Folder::Unread { .. })
    }

    /// Whether the newest files that are known are only in the folder.
    pub(super) fn is_uncommitted(&self) -> bool {
        !self.trees.is_empty() && self.trees.last() != self.committed.as_ref()
    }

    pub(super) fn compare(&self, tree: &Tree) -> Seen {
        match self.trees.last() {
            Some(last) if last == tree => Seen::Same,
            Some(_) if self.trees.contains(tree) => Seen::Old,
            Some(_) if self.has_gap => Seen::MaybeOld,
            _ => Seen::New,
        }
    }

    /// After the user has answered a question about the newest files.
    pub(super) fn answered(self) -> Self {
        let again = self.trees.last().cloned();
        let trees = self.trees.into_iter().chain(again).collect();
        Self { trees, ..self }
    }

    fn has_answer(&self) -> bool {
        self.trees.windows(2).any(|pair| pair[0] == pair[1])
    }

    /// Whether the user has answered for these files, and all that came since
    /// had been there before as well.
    fn is_answered(&self, tree: &Tree) -> bool {
        let is_answer = |pair: &[Tree]| pair.iter().all(|one| one == tree);
        let Some(nth) = self.trees.windows(2).rposition(is_answer) else {
            return false;
        };
        let was_there = |(nth, tree): (usize, &Tree)| self.trees[..nth].contains(tree);
        (self.trees.iter().enumerate()).skip(nth + 2).all(was_there)
    }

    /// No answer of the user counts any more.
    fn without_answers(self) -> Self {
        let mut trees = self.trees;
        trees.dedup();
        Self { trees, ..self }
    }

    /// After the folder had files that aren't in the list.
    fn with_gap(self) -> Self {
        Self {
            has_gap: true,
            ..self.without_answers()
        }
    }

    /// After somebody has looked at the folder.
    pub(super) fn with(self, tree: &Tree) -> Self {
        let is_new = self.trees.last() != Some(tree);
        let new = is_new.then(|| tree.clone());
        let trees: Vec<Tree> = self.trees.into_iter().chain(new).collect();
        let too_many = trees.len().saturating_sub(LONGEST_HISTORY);
        // The first ones next to themselves would look like an answer.
        let is_twice = too_many > 0 && trees.get(too_many + 1) == trees.first();
        let too_many = too_many + usize::from(is_twice);
        let kept = |nth: &usize| *nth == 0 || *nth > too_many;
        let trees = trees.into_iter().enumerate();
        let files = Self {
            folder: Folder::Known,
            trees: trees
                .filter_map(|(nth, tree)| kept(&nth).then_some(tree))
                .collect(),
            ..self
        };
        if too_many > 0 && !files.has_gap {
            files.with_gap()
        } else {
            files
        }
    }

    /// After this step has begun to change them.
    pub(super) fn begun(self, record: &StepRecord) -> Self {
        let told = &record.before.told;
        let orders = told.iter().filter_map(Open::order);
        let folder = Folder::Unread {
            told: orders.collect(),
        };
        Self { folder, ..self }
    }

    /// After the user has got the folder.
    pub(super) fn taken(self) -> Self {
        let was_known = self.now().is_some();
        let folder = Folder::Theirs { was_known };
        Self { folder, ..self }
    }

    /// After a push of the newest commit.
    pub(super) fn pushed(self) -> Self {
        let is_pushed = |tree: &Tree| Some(tree) == self.committed.as_ref();
        let Some(first) = self.trees.iter().rposition(is_pushed) else {
            return self;
        };
        let trees: Vec<Tree> = self.trees.into_iter().skip(first).collect();
        Self {
            has_gap: self.has_gap && trees.len() > 1,
            trees,
            ..self
        }
    }
}

impl Work {
    /// The files that the folder has now, if somebody knows them.
    pub fn tree(&self) -> Option<&Tree> {
        self.files.now()
    }
}

/// The files of the folder, compared with those since the last push and those
/// of earlier rounds.
fn compare(work: &Work, tree: &Tree) -> Seen {
    let is_of_past = work.past.iter().any(|mark| mark.tree == *tree);
    match work.files.compare(tree) {
        Seen::New | Seen::MaybeOld if is_of_past => Seen::Old,
        seen => seen,
    }
}

/// The work after somebody has seen these files in the folder.
fn see(work: Work, tree: &Tree, seen: Seen) -> (Work, Seen) {
    let told = match &work.files.folder {
        Folder::Unread { told } if seen == Seen::New => told.clone(),
        _ => Vec::new(),
    };
    let work = if seen == Seen::Old || seen == Seen::MaybeOld {
        with_all_open(work)
    } else {
        work
    };
    let files = work.files.with(tree);
    let begun = work.begun.into_iter().chain(told).collect();
    (
        Work {
            begun,
            files,
            ..work
        },
        seen,
    )
}

/// The work after the user has given back the folder with these files. If they
/// are older ones and a step was cut short right before, that may have brought
/// them back, and the user has to hear of it.
pub(super) fn see_theirs(work: Work, tree: &Tree) -> (Work, Option<Standstill>) {
    let was_known = work.files.folder == Folder::Theirs { was_known: true };
    let seen = compare(&work, tree);
    let had_answer = work.files.has_answer();
    let (work, seen) = see(work, tree, seen);
    let files = match (was_known, seen) {
        (true, Seen::Same) => work.files,
        // It was about other files, but the user knows these as well.
        (true, _) if had_answer => work.files.without_answers().answered(),
        (true, _) => work.files,
        (false, _) => work.files.with_gap(),
    };
    let work = Work { files, ..work };
    if was_known {
        return (work, None);
    }
    if seen == Seen::Same {
        return (work, None);
    }
    let sign = match seen {
        Seen::Old => Some(Standstill::OldTree),
        Seen::MaybeOld => Some(Standstill::MaybeOldTree),
        Seen::Same | Seen::New => None,
    };
    // The user may have changed what the step had brought back.
    (with_all_open(work), sign)
}

/// Nothing counts as carried out any more.
pub(super) fn with_all_open(work: Work) -> Work {
    Work {
        open: work.carried_out.into_iter().chain(work.open).collect(),
        carried_out: Vec::new(),
        begun: Vec::new(),
        ..work
    }
}

/// The work after a step has come to its end in the folder.
pub(super) fn see_result(work: Work, result: &Yield) -> (Work, Seen) {
    let files = work.files.clone();
    let files = match result {
        Yield::Files { tree, .. } | Yield::OnlyWords { tree, .. } => {
            let seen = match compare(&work, tree) {
                // The user has answered for the files that the agent began with.
                Seen::MaybeOld if files.has_answer() => Seen::New,
                seen => seen,
            };
            return see(work, tree, seen);
        }
        Yield::Tested { tree, .. } => {
            let seen = match compare(&work, tree) {
                // Tests that switch a file would never come to an end.
                Seen::Old if files.is_answered(tree) => Seen::New,
                seen => seen,
            };
            return see(work, tree, seen);
        }
        Yield::Read(tree) => {
            let seen = compare(&work, tree);
            return see(work, tree, seen);
        }
        // A merge only adds to what is there.
        Yield::MergedMain(Merged::Done { tree, .. } | Merged::Conflict { tree, .. }) => {
            files.with(tree)
        }
        Yield::MergedMain(Merged::Nothing) => Files {
            folder: Folder::Known,
            ..files
        },
        _ => files,
    };
    (Work { files, ..work }, Seen::Same)
}
