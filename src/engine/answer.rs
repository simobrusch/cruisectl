//! What Jira made of a step, which may differ from what we asked for.

use std::mem;

use super::board::{Step, Target};
use super::call::Reply;
use super::change::{Change, Progress};
use super::failure::Failure;
use super::state::State;
use super::text;
use super::wish::Wish;
use crate::domain::{Status, StoryKey};
use crate::ports::{Refusal, Unplanned};

impl Change {
    /// Jira picked the status of a moved story.
    fn pick(&mut self, picked: &Status) {
        if let Some(Step::Move { to, .. }) = self.steps.front_mut() {
            if !to.statuses.contains(&picked.id) {
                self.label.done = text::moved_on(&self.label.done, &picked.name);
                self.place = format!("to {}", picked.name);
            }
            *to = Target::exactly(picked.clone());
        }
        let back = self.back.take();
        self.back = back.and_then(|back| back.with_status(picked));
    }

    /// Goes on without the stories that Jira refused. Returns whether any
    /// story of the first step is left.
    fn leave_out(&mut self, mut refused: Vec<Refusal>) -> bool {
        let moving: Vec<StoryKey> = self.steps.front().map_or(&[][..], Step::keys).to_vec();
        refused.retain(|story| moving.contains(&story.key));
        self.refused.extend(refused);
        let gone = self.refused_keys();
        let steps = mem::take(&mut self.steps).into_iter();
        self.steps = steps.filter_map(|step| step.without(&gone)).collect();
        let back = self.back.take();
        self.back = back.and_then(|back| back.without(&gone));
        moving.iter().any(|key| !gone.contains(key))
    }
}

/// The next move of the story waited for this one, so it starts from the status
/// that Jira picked. The board showed another one until then.
pub fn follow(wishes: &mut [Wish], moved: &StoryKey, shown: &Status, picked: &Status) {
    let mut steps = wishes.iter_mut().flat_map(|wish| &mut wish.change.steps);
    let from = steps.find_map(|step| match step {
        Step::Move { key, from, .. } if key == moved => Some(from),
        _ => None,
    });
    if let Some(from) = from.filter(|from| from.id == shown.id) {
        from.clone_from(picked);
    }
}

impl State {
    /// Jira did not make the next step, or perhaps. It surely refused these
    /// stories, so whatever is found out later is not about them.
    pub fn not_taken(&mut self, id: u64, failed: Unplanned) -> Failure {
        if let Some(change) = self.changes.iter_mut().find(|change| change.id == id) {
            change.leave_out(failed.refused);
        }
        Failure::Port(failed.error)
    }

    /// Jira took the next step of the change, perhaps not for every story and
    /// with another status than the board showed. From here on the step is what
    /// Jira made of it. Returns `false` if it made nothing.
    pub fn took(&mut self, id: u64, reply: Reply) -> bool {
        self.note_recent(id);
        let Some(change) = self.changes.iter_mut().find(|change| change.id == id) else {
            return false;
        };
        match reply {
            Reply::Ranked => {}
            Reply::Moved(picked) => {
                if let Some(Step::Move { key, to, .. }) = change.steps.front() {
                    follow(&mut self.wishes, key, &to.shown, &picked);
                }
                change.pick(&picked);
            }
            Reply::Planned(refused) => {
                if !change.leave_out(refused) {
                    self.goes_on(id);
                    return false;
                }
            }
        }
        change.progress = Progress::Taken;
        true
    }
}
