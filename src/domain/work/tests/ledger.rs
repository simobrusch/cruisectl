//! Follows what the user wanted and made until GitHub has it, or until the user
//! was told about it. It looks at the real files, and at the work only as the
//! user sees it: what is left over, and what a question says.

use super::contents::{Mark, mark};
use super::world::World;
use crate::domain::work::*;

#[derive(Default)]
pub struct Ledger {
    items: Vec<Mark>,
    /// Orders that were carried out until the user threw that away, which is
    /// their choice.
    taken_out: Vec<Mark>,
}

impl Ledger {
    /// The user has worked in the folder. What they took out is their choice.
    pub fn worked_by_hand(&mut self, work: &Work, world: &World) {
        let done = work.carried_out.iter().filter_map(mark);
        let is_gone = |mark: &Mark| !world.contents.has(&world.folder, mark);
        self.taken_out.extend(done.filter(is_gone));
        self.items.retain(|item| !self.taken_out.contains(item));
        let now = world.changes();
        let is_kept = |item: &Mark| matches!(item, Mark::Order(_)) || now.contains(item);
        self.items.retain(is_kept);
        let is_new = |mark: &Mark| !self.items.contains(mark) && !world.is_on_github(mark);
        let new: Vec<Mark> = now.into_iter().filter(is_new).collect();
        self.items.extend(new);
    }

    /// No order and no change of the user may end without being pushed, asked
    /// about or named, and none may count as done that isn't in the files.
    pub fn follow(&mut self, before: &Work, event: &Event, after: &Work, world: &World) {
        if let Event::User(wish) = event
            && before != after
        {
            self.settle(before, wish, after, world);
            self.items.extend(new_orders(before, wish, after));
        }
        self.items.retain(|item| !world.is_on_github(item));
        // If the work opens it again, it counts again.
        let is_open = |item: &mut Mark| names(&after.open, item);
        self.items.extend(self.taken_out.extract_if(.., is_open));
        // As long as a step runs in the folder, nobody can know its files.
        if is_changing(after) {
            return;
        }
        let context = || format!("{event:?}\nbefore {before:?}\nafter {after:?}");
        for item in &self.items {
            assert!(is_shown(item, after, world), "{item:?} lost: {}", context());
        }
        let Some(tree) = after.tree() else {
            return;
        };
        assert_eq!(tree, &world.folder, "other files: {}", context());
        for done in after.left_over().iter().flat_map(|left| &left.done) {
            let mark = mark(done).expect("an order");
            let is_there = world.contents.has(&world.folder, &mark) || world.is_committed(&mark);
            let is_there = is_there || self.taken_out.contains(&mark);
            assert!(is_there, "{mark:?} isn't done: {}", context());
        }
    }

    /// Whatever the user answers, they have read the question.
    fn settle(&mut self, before: &Work, wish: &Wish, after: &Work, world: &World) {
        let is_sent = *wish == Wish::Sent && after.phase == Phase::WithTeam;
        let is_told = |item: &Mark| match (&before.hold, item) {
            (Some(Hold::Needs(Need::NoProgress { open, .. })), Mark::Order(_)) => {
                *wish == Wish::Go && names(open, item)
            }
            (Some(Hold::Needs(Need::NoProgress { sign, .. })), Mark::Change(_)) => {
                !world.changes().contains(item) && *sign != Standstill::NothingChanged
            }
            (Some(Hold::Needs(Need::NotFinished { left, .. })), Mark::Order(_)) => {
                is_sent && (names(&left.orders, item) || names(&left.done, item))
            }
            _ => false,
        };
        self.items.retain(|item| !is_told(item));
    }
}

fn names(open: &[Open], item: &Mark) -> bool {
    open.iter().any(|open| mark(open).as_ref() == Some(item))
}

/// The orders that the user has just given. The work has to know them at once.
fn new_orders(before: &Work, wish: &Wish, after: &Work) -> Vec<Mark> {
    let count = match (wish, &before.hold) {
        (Wish::SendBack(_), _) => 1,
        (Wish::Undo, Some(Hold::Weakened(ids))) => ids.len(),
        _ => 0,
    };
    let is_new = |open: &&Open| open.order().is_some_and(|id| id >= before.next_order);
    let new: Vec<Mark> = after.open.iter().filter(is_new).filter_map(mark).collect();
    assert_eq!(new.len(), count, "an order got lost at once: {after:?}");
    new
}

fn is_changing(work: &Work) -> bool {
    (work.step.as_ref()).is_some_and(|record| record.step.changes_files())
}

fn is_shown(item: &Mark, work: &Work, world: &World) -> bool {
    let left = work.left_over().unwrap_or_default();
    match (item, &work.hold) {
        (Mark::Order(_), Some(Hold::Needs(Need::NoProgress { open, .. }))) if names(open, item) => {
            true
        }
        (Mark::Order(_), _) => names(&left.orders, item) || names(&left.done, item),
        // It isn't in the folder any more, so only a question can say so.
        (Mark::Change(_), Some(Hold::Needs(Need::NoProgress { sign, .. })))
            if !world.changes().contains(item) =>
        {
            *sign != Standstill::NothingChanged
        }
        (Mark::Change(_), _) => {
            left.change != Change::No || world.is_committed(item) && left.commit.is_some()
        }
    }
}
