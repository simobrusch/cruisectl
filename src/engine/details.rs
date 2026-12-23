//! Everything about one story, for as long as somebody reads it.

use super::Engine;
use super::core::CALL_LIMIT;
use super::sync::{Feed, fetch};
use crate::domain::{StoryDetails, StoryKey, Unread};
use crate::ports::PortError;

const NEEDS_SCOPE: &str = "Reading whole stories needs the scope read:jira-work.";
const LOGIN_CHANGED: &str = "The login changed meanwhile.";

impl Engine {
    /// Asks Jira, but not as long as for a sync: somebody waits for it. Nothing of
    /// it is kept, except that the login is refused: an open story asks again and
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
        if let Some(why) = turns.rejection() {
            return Err(unread(&PortError::Login(why)));
        }
        let ask = async move { jira.details(&key, known_comments).await };
        let answer = tokio::select! {
            // First, so that nothing of an old account is ever told.
            biased;
            () = self.until_other_login(login) => return Err(Unread::for_now(LOGIN_CHANGED)),
            answer = fetch(CALL_LIMIT, "Jira", ask) => answer,
        };
        if let Err(PortError::Login(why)) = &answer
            && why.is_refused()
            && self.take_jira(login, Err(PortError::Login(why.clone())))
        {
            turns.reject(why.clone());
        }
        answer.map(Box::new).map_err(|error| unread(&error))
    }
}

/// After a new login, a refused one gets better by itself. What the login may not
/// do stays as it is.
fn unread(error: &PortError) -> Unread {
    let (is_final, lacks_scope) = match error {
        PortError::Login(why) => (!why.is_refused(), why.lacks_scope()),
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
