//! Where the board showed the stories.

use std::collections::HashMap;

use crate::domain::{Story, StoryKey};
use crate::engine::board::Step;

/// The statuses and sprints of each story since its last change began.
#[derive(Default)]
pub struct Places(HashMap<StoryKey, Vec<(String, Option<u64>)>>);

impl Places {
    pub fn forget_all_but(&mut self, keys: &[StoryKey]) {
        self.0.retain(|key, _| keys.contains(key));
    }

    pub fn note(&mut self, shown: &[Story]) {
        for story in shown {
            let seen = self.0.entry(story.key.clone()).or_default();
            let place = (story.status.name.clone(), story.sprint);
            if !seen.contains(&place) {
                seen.push(place);
            }
        }
    }

    /// Nobody asked to take a story away from a place that was never shown: a
    /// colleague put it there, and the board hid that.
    pub fn assert_shown(&self, step: &Step) {
        let in_sprint = |key: &StoryKey, sprint: Option<u64>| {
            let known = self.0[key].iter().any(|place| place.1 == sprint);
            assert!(known, "{key} was never shown in {sprint:?}");
        };
        match step {
            Step::Move { key, from, .. } => {
                // A waiting move starts from the status that Jira picked, but the
                // board only ever showed the first one of the column.
                let is_picked = |shown: &str| shown == "Done" && from.name == "Released";
                let known = self.0[key]
                    .iter()
                    .any(|place| place.0 == from.name || is_picked(&place.0));
                assert!(known, "{key} was never shown in {}", from.name);
            }
            Step::Rank { key, from, .. } => in_sprint(key, *from),
            Step::Sprint { keys, from, .. } => {
                keys.iter()
                    .zip(from)
                    .for_each(|(key, from)| in_sprint(key, *from));
            }
        }
    }
}
