//! Everything about one story, for as long as somebody reads it.

use super::Engine;
use super::core::CALL_LIMIT;
use super::sync::{Feed, fetch};
use crate::domain::{StoryDetails, StoryKey, Unread};
use crate::ports::{LoginProblem, PortError};

const NEEDS_SCOPE: &str = "Reading whole stories needs the scope read:jira-work.";
const LOGIN_CHANGED: &str = "The login changed meanwhile.";

impl Engine {
    /// Asks Jira, but not as long as for a sync: somebody waits for it. Nothing of
    /// it is kept, except that nobody may ask now: an open story asks again and
    /// again, and that could lock the account.
    pub async fn details(
        &self,
        key: StoryKey,
        known_comments: Option<u64>,
    ) -> Result<Box<StoryDetails>, Unread> {
        let turns = self.sources().turns(Feed::Jira);
        let (jira, login) = {
            let mut state = self.lock();
            let jira = self.jira_now(&mut state);
            (jira, *self.logins().borrow())
        };
        if let Some(why) = turns.closed() {
            return Err(unread(&why));
        }
        let ask = async move { jira.details(&key, known_comments).await };
        let answer = tokio::select! {
            // First, so that nothing of an old account is ever told.
            biased;
            () = self.until_other_login(login) => return Err(Unread::for_now(LOGIN_CHANGED)),
            answer = fetch(CALL_LIMIT, "Jira", ask) => answer,
        };
        if let Err(why) = &answer
            && why.closes_service()
            && self.take_jira(login, Err(why.clone()))
        {
            turns.close(why.clone());
        }
        answer.map(Box::new).map_err(|error| unread(&error))
    }
}

/// After a new login, a refused one gets better by itself. What the login may not
/// do stays as it is.
fn unread(error: &PortError) -> Unread {
    let (is_final, lacks_scope) = match error {
        PortError::Login { problem, .. } => (
            !problem.is_refused(),
            *problem == LoginProblem::MissingScope,
        ),
        _ => (false, false),
    };
    let why = if lacks_scope {
        format!("{NEEDS_SCOPE} {error}")
    } else {
        error.to_string()
    };
    Unread { why, is_final }
}

#[cfg(test)]
mod tests;
