//! What is known about whether stories can be started, for as long as the engine runs. The
//! database has the same.

use std::collections::HashMap;

use super::Engine;
use super::state::State;
use super::trouble::Source;
use crate::domain::{Fingerprint, Holds, JiraAccount, ReadyBy, Story, StoryDetails, StoryKey};
use crate::store::SavedReady;

#[derive(Default)]
pub struct Marks(HashMap<(String, StoryKey), Mark>);

struct Mark {
    saved: SavedReady,
    /// Whether somebody has read the story since, and it was another one. The times alone
    /// would not tell that something changed while it was read for the answer.
    is_other: bool,
}

/// What a story that was just read says about its mark.
#[derive(Debug, Default, PartialEq, Eq)]
struct Look {
    has_news: bool,
    /// What the database has, and the same with a newer time.
    renewed: Option<(SavedReady, SavedReady)>,
}

impl Marks {
    /// Takes the place of what was known about this story.
    fn learn(&mut self, saved: SavedReady) {
        let place = (saved.site.to_ascii_lowercase(), saved.story.clone());
        let is_other = false;
        self.0.insert(place, Mark { saved, is_other });
    }

    fn find(&mut self, site: &str, story: &StoryKey) -> Option<&mut Mark> {
        self.0.get_mut(&(site.to_ascii_lowercase(), story.clone()))
    }

    /// The story still says the same, or it doesn't.
    fn look(&mut self, site: &str, now: &StoryDetails) -> Look {
        let Some(mark) = self.find(site, &now.key) else {
            return Look::default();
        };
        let record = &mark.saved.record;
        // Then nobody knows what the comments say.
        if now.comments_problem.is_some() && matches!(record.by, ReadyBy::Agent(_)) {
            return Look::default();
        }
        let is_other = !record.is_about(&Fingerprint::of_details(now));
        let mut look = Look {
            has_news: is_other != mark.is_other,
            renewed: None,
        };
        mark.is_other = is_other;
        if !is_other && now.updated.is_some() && record.updated != now.updated {
            let old = mark.saved.clone();
            mark.saved.record.updated = now.updated;
            look.has_news = true;
            look.renewed = Some((old, mark.saved.clone()));
        }
        look
    }

    fn show(&self, site: &str, stories: &mut [Story]) {
        let site = site.to_ascii_lowercase();
        for story in stories {
            let Some(mark) = self.0.get(&(site.clone(), story.key.clone())) else {
                continue;
            };
            let record = &mark.saved.record;
            let holds = if mark.is_other {
                Holds::Changed
            } else {
                record.holds(story.updated)
            };
            story.show_mark(record, holds);
        }
    }
}

impl State {
    pub fn load_marks(&mut self) {
        for saved in self.loaded(Source::SavedMarks, self.store.ready_records()) {
            self.marks.learn(saved);
        }
    }

    /// Where the stories are. `None` as long as nobody knows, since the same key means
    /// another story at another site.
    fn site_of_marks(&self) -> Option<&str> {
        let account: Option<&JiraAccount> = self.whose.account.as_ref();
        let site = account.map(|account| account.site.as_str());
        site.or(self.demo.then_some(""))
    }

    pub fn show_marks(&self, stories: &mut [Story]) {
        if let Some(site) = self.site_of_marks() {
            self.marks.show(site, stories);
        }
    }
}

impl Engine {
    /// Somebody has saved this answer.
    pub(super) fn learn_mark(&self, saved: SavedReady) {
        self.change(|state| state.marks.learn(saved));
    }

    /// The story was just read with this login. If it still says the same as when it was
    /// checked, the answer holds again without another check.
    pub(super) fn compare_mark(&self, login: u64, story: &StoryDetails) {
        let renewed = {
            let mut state = self.lock();
            if state.stop.is_on || *self.logins().borrow() != login {
                return;
            }
            let Some(site) = state.site_of_marks().map(String::from) else {
                return;
            };
            let look = state.marks.look(&site, story);
            if look.has_news {
                self.publish(&mut state);
            }
            look.renewed
        };
        if let Some((old, new)) = renewed {
            let book = self.book();
            // Nobody has to wait for it. If it gets lost, the next reader finds the same.
            tokio::spawn(async move {
                if book.renew_ready(old, new).await.is_err() {
                    tracing::warn!("the time of a mark could not be saved");
                }
            });
        }
    }
}

#[cfg(test)]
mod tests;
