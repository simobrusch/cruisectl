//! Whose sessions a snapshot has, and which of them still run.

use super::{Session, Shell, Snapshot};

impl Snapshot {
    /// Whether the session is about a story of the site that is shown.
    pub fn is_of_site(&self, session: &Session) -> bool {
        match (&session.account, &self.account) {
            (Some(its), Some(shown)) => its.has_same_site(shown),
            (its, shown) => its.is_none() && shown.is_none(),
        }
    }

    /// The key, with the site and the login of the session if others are shown.
    pub fn story_of(&self, session: &Session) -> String {
        let mut name = session.story.to_string();
        if let Some(its) = &session.account {
            if !self.is_of_site(session) {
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

    pub fn running_shells(&self) -> Vec<String> {
        let shells = self.shells.iter().filter(|x| !x.state.is_over());
        shells.map(Shell::name).collect()
    }
}
