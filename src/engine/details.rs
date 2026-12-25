//! Everything about one story, for as long as somebody reads it.

use std::sync::Arc;

use super::Engine;
use super::core::CALL_LIMIT;
use super::sync::{Feed, fetch};
use crate::domain::{JiraAccount, StoryDetails, StoryKey, Unread};
use crate::ports::{Jira, LoginProblem, PortError};

const NEEDS_SCOPE: &str = "Reading whole stories needs the scope read:jira-work.";
const LOGIN_CHANGED: &str = "The login changed meanwhile.";

/// Why the story of a work can't be told.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum NoStory {
    /// The user is logged in here now. A story there with the same key is another one.
    Elsewhere(JiraAccount),
    Unread(Unread),
}

impl Engine {
    /// Asks Jira, but not as long as for a sync: somebody waits for it. Nothing of
    /// it is kept, except that nobody may ask now: an open story asks again and
    /// again, and that could lock the account.
    pub async fn details(
        &self,
        key: StoryKey,
        known_comments: Option<u64>,
    ) -> Result<Box<StoryDetails>, Unread> {
        let (jira, login, _) = self.jira_of_now();
        self.details_from(jira, login, key, known_comments).await
    }

    /// The story of a work, but only from the site where the user handed it over.
    pub(super) async fn story_of(
        &self,
        key: StoryKey,
        account: Option<&JiraAccount>,
    ) -> Result<Box<StoryDetails>, NoStory> {
        let (jira, login, now) = self.jira_of_now();
        // Without an account, Jira gives no story, but it says what is wrong.
        if let Some(now) = now
            && !account.is_some_and(|account| account.has_same_site(&now))
        {
            return Err(NoStory::Elsewhere(now));
        }
        let story = self.details_from(jira, login, key, None).await;
        story.map_err(NoStory::Unread)
    }

    /// With the number of its login and its account, if anybody knows it.
    fn jira_of_now(&self) -> (Arc<dyn Jira>, u64, Option<JiraAccount>) {
        let mut state = self.lock();
        let jira = self.jira_now(&mut state);
        let account = state.whose.account.clone();
        (jira, *self.logins().borrow(), account)
    }

    async fn details_from(
        &self,
        jira: Arc<dyn Jira>,
        login: u64,
        key: StoryKey,
        known_comments: Option<u64>,
    ) -> Result<Box<StoryDetails>, Unread> {
        let turns = self.sources().turns(Feed::Jira);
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
