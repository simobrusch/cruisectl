//! What somebody looks at, for as long as they do.

use super::Engine;
use super::sync::{Feed, fetch};
use super::trouble::Source;
use crate::domain::{Content, Subject};
use crate::ports::{LOOK_LIMIT, PortError};

const LOGIN_CHANGED: &str = "The login changed meanwhile.";

impl Engine {
    /// A work is here. For the rest it asks GitHub, but not as long as for a sync: somebody
    /// waits for it. Nothing of it is kept but a plan for a merge, whose question needs it,
    /// and that nobody may ask now: an open view asks again and again. The error is for the
    /// user.
    pub async fn look_at(&self, at: Subject) -> Result<Box<Content>, String> {
        if let Subject::Work(work) = at {
            let page = self.work_page(work).await?;
            return Ok(Box::new(Content::Work(Box::new(page))));
        }
        let turns = self.sources().turns(Feed::GitHub);
        if let Some(why) = turns.closed() {
            return Err(why.to_string());
        }
        let github = self.ports().github.clone();
        let login = *self.github_logins().borrow();
        let asked = at.clone();
        let since = self.lock().github.begins_look();
        let ask = async move { github.look(&asked).await };
        let answer = tokio::select! {
            // First, so that nothing of an old login is ever told.
            biased;
            () = self.until_other_github_login(login) => return Err(LOGIN_CHANGED.into()),
            answer = fetch(LOOK_LIMIT, "GitHub", ask) => answer,
        };
        match answer {
            Ok(content) => {
                let mut state = self.lock();
                let is_same_login = *self.github_logins().borrow() == login;
                if let (Subject::MergePlan(id), Content::MergePlan(plan)) = (&at, &content)
                    && is_same_login
                {
                    state.github.keep_plan(id, plan, since);
                }
                Ok(Box::new(state.github.with_answers(&at, content)))
            }
            Err(why) => {
                if why.closes_service() {
                    self.close_github(login, &why);
                }
                Err(why.to_string())
            }
        }
    }

    /// From here on nobody asks, and everybody sees why.
    pub(super) fn close_github(&self, login: u64, why: &PortError) {
        let mut state = self.lock();
        if state.stop.is_on || *self.github_logins().borrow() != login {
            return;
        }
        state
            .trouble
            .accept::<()>(Source::GitHub, "GitHub", Err(why.clone()));
        self.sources().turns(Feed::GitHub).close(why.clone());
        self.publish(&mut state);
    }
}
