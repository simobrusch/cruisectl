//! What happens when a work leaves the loop, or when people can read its pull
//! request, and something is left to do.
//!
//! Nothing is pushed then without the user's word, and nothing that the user
//! wanted or made is dropped without a question or a word about it.

use super::turn::Turn;
use super::{
    Change, Facts, Files, Folder, Hold, LeftOver, Need, Next, Open, Phase, Step, StepRecord, Work,
};

impl Work {
    /// What the user wanted or made and GitHub doesn't have. This is the one
    /// rule for it: before the team gets the work it is a question, and what a
    /// work that is over has left behind has to be shown.
    pub fn left_over(&self) -> Option<LeftOver> {
        let is_order = |open: &&Open| open.order().is_some();
        let left = LeftOver {
            orders: self.open.iter().filter(is_order).cloned().collect(),
            done: self.carried_out.clone(),
            commit: self.unpushed().cloned(),
            change: self.change(),
            // Until then, the user is asked about a lost part, and the steps go on from
            // what is there.
            is_incomplete: self.has_lost && self.phase.is_over(),
        };
        Some(left).filter(|left| *left != LeftOver::default())
    }

    fn change(&self) -> Change {
        let changes_files = |record: &StepRecord| record.step.changes_files();
        let is_changing = self.step.as_ref().is_some_and(changes_files);
        let has_folder = self.files != Files::default();
        match self.files.folder {
            Folder::Theirs { .. } => Change::Theirs,
            Folder::Unread { .. } if has_folder && !is_changing => Change::Unread,
            _ if self.files.is_uncommitted() => Change::Yes,
            _ => Change::No,
        }
    }
}

impl Turn<'_> {
    /// Somebody marked it as ready.
    pub(super) fn became_ready(self, work: Work, facts: &Facts) -> Next {
        let is_pushing = |record: &StepRecord| record.step == Step::Push && record.attempt > 0;
        if work.step.as_ref().is_some_and(is_pushing) {
            // Too late for a question. The next facts come after its end.
            return Next::rest(work);
        }
        match work.left_over() {
            None => self.now_with_team(work, facts),
            // It goes on once somebody has looked at the folder.
            Some(left) if left.change == Change::Unread && work.step.is_some() => Next::rest(work),
            Some(left) if left.change == Change::Unread => self.begin(work, Step::ReadFolder),
            Some(_) => self.ask_to_finish(work),
        }
    }

    /// Goes on now that the files are known.
    pub(super) fn after_look(self, work: Work) -> Next {
        if work.hold.is_some() || !needs_a_word(&work) {
            self.proceed(work)
        } else if work.left_over().is_none() {
            self.give_to_team(work)
        } else {
            self.ask_to_finish(work)
        }
    }

    /// The step that runs may end meanwhile, but no other one begins.
    pub(super) fn ask_to_finish(self, work: Work) -> Next {
        let need = Need::NotFinished {
            left: work.left_over().unwrap_or_default(),
            points: other_points(&work.open),
        };
        self.ask(work, need)
    }

    /// The user wants the rest. Afterwards the team has it again.
    pub(super) fn finish_the_rest(self, work: Work) -> Next {
        let work = Work {
            is_finishing: true,
            ..work
        };
        let has_orders = work.open.iter().any(|open| open.order().is_some());
        match work.phase {
            // The question may have replaced one about weakened checks, so
            // somebody has to look for them again.
            Phase::Doing(Step::Push) if work.step.is_none() => self.go_to(work, Step::Inspect),
            Phase::Doing(_) => self.resume(work),
            _ if has_orders => self.carry_out_orders(super::user::new_rounds(work)),
            _ => self.go_to(work, Step::Test),
        }
    }

    /// The team has it as it is on GitHub. The orders are dropped, and what
    /// wasn't pushed stays in the folder.
    fn leave_it(self, work: Work) -> Next {
        let work = Work {
            open: told_points(&work),
            carried_out: Vec::new(),
            ..work
        };
        self.finish(work, Phase::WithTeam)
    }

    /// The user has sent it, maybe without a thought of what is still open.
    pub(super) fn sent(self, work: Work) -> Next {
        let is_answer = matches!(&work.hold, Some(Hold::Needs(Need::NotFinished { .. })));
        if is_answer || work.phase == Phase::WithTeam || work.left_over().is_none() {
            self.leave_it(work)
        } else {
            self.ask_to_finish(work)
        }
    }
}

/// Whether people can read it, and the user hasn't said yet that the rest has
/// to be finished all the same.
pub(super) fn needs_a_word(work: &Work) -> bool {
    work.is_ready && !work.is_finishing
}

/// The open points that the user has heard of. The others are news for them,
/// also when the team has the work.
fn told_points(work: &Work) -> Vec<Open> {
    match &work.hold {
        _ if work.phase == Phase::WithTeam => work.open.clone(),
        Some(Hold::Needs(Need::NotFinished { points, .. })) => points.clone(),
        Some(Hold::Needs(
            Need::RoundsUsed(open) | Need::NoProgress { open, .. } | Need::Disputed(open),
        )) => other_points(open),
        _ => Vec::new(),
    }
}

/// Those that aren't an order of the user.
fn other_points(open: &[Open]) -> Vec<Open> {
    open.iter()
        .filter(|open| open.order().is_none())
        .cloned()
        .collect()
}
