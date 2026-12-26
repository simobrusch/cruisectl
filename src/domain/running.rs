//! Whose sessions a snapshot has, and which of them still run.

use super::work::WorkView;
use super::{JiraAccount, Session, Shell, Snapshot, StoryKey};

impl Snapshot {
    /// Whether the session is about a story of the site that is shown.
    pub fn is_of_site(&self, session: &Session) -> bool {
        self.is_same_site(session.account.as_ref())
    }

    pub fn is_same_site(&self, account: Option<&JiraAccount>) -> bool {
        match (account, self.account.as_ref()) {
            (Some(its), Some(shown)) => its.has_same_site(shown),
            (its, shown) => its.is_none() && shown.is_none(),
        }
    }

    /// The key, with the site and the login of the session if others are shown.
    pub fn story_of(&self, session: &Session) -> String {
        self.name_of(&session.story, session.account.as_ref())
    }

    /// The same for a work.
    pub fn story_of_work(&self, work: &WorkView) -> String {
        self.name_of(&work.story, work.account.as_ref())
    }

    fn name_of(&self, story: &StoryKey, account: Option<&JiraAccount>) -> String {
        let mut name = story.to_string();
        if let Some(its) = account {
            if !self.is_same_site(account) {
                name = format!("{name} at {}", its.site);
            }
            let shown = self.account.as_ref();
            if shown.is_some_and(|shown| !its.has_same_email(shown)) {
                name = format!("{name} as {}", its.email);
            }
        }
        name
    }

    /// The names of the sessions that a stop of the engine would end.
    pub fn running_sessions(&self) -> Vec<String> {
        let agents = self.sessions.iter().filter(|x| !x.state.is_over());
        let agents = agents.map(|x| format!("{} ({})", x.agent, self.story_of(x)));
        agents.chain(self.running_shells()).collect()
    }

    /// Those of them that are real: the agents of a demo are made up.
    pub fn sessions_to_lose(&self) -> Vec<String> {
        if self.demo {
            self.running_shells()
        } else {
            self.running_sessions()
        }
    }

    fn stories_of_works(&self, are_meant: impl Fn(&WorkView) -> bool) -> Vec<String> {
        let works = self.works.iter().flatten();
        let works = works.filter(|work| are_meant(work));
        works.map(|work| self.story_of_work(work)).collect()
    }

    /// What agents do by themselves after a start of the engine, if anything.
    pub fn works_at_start(&self) -> Option<String> {
        let going_on = self.stories_of_works(WorkView::goes_on_later).join(", ");
        let waiting = self.stories_of_works(WorkView::waits_to_begin).join(", ");
        match (&*going_on, &*waiting) {
            ("", "") => None,
            (_, "") => Some(format!("Agents go on with {going_on}.")),
            ("", _) => Some(format!("Agents will begin {waiting} by themselves.")),
            _ => Some(format!(
                "Agents go on with {going_on} and will begin {waiting} by themselves."
            )),
        }
    }

    /// What a stop of the engine means for the works, if there are any.
    pub fn works_at_stop(&self) -> Option<String> {
        let going_on = self.stories_of_works(WorkView::goes_on_later);
        let going_on = (!going_on.is_empty()).then(|| {
            let names = going_on.join(", ");
            format!("Agents work on {names}. They stop now and go on after the next start.")
        });
        let waiting = self.stories_of_works(WorkView::waits_to_begin);
        let waiting = match &waiting[..] {
            [] => None,
            [one] => Some(format!(
                "{one} waits to begin and will do so by itself after the next start."
            )),
            all => Some(format!(
                "{} wait to begin and will do so by themselves after the next start.",
                all.join(", ")
            )),
        };
        let lines: Vec<String> = going_on.into_iter().chain(waiting).collect();
        (!lines.is_empty()).then(|| lines.join(" "))
    }

    pub fn running_shells(&self) -> Vec<String> {
        let shells = self.shells.iter().filter(|x| !x.state.is_over());
        shells.map(Shell::name).collect()
    }
}
