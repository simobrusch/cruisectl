//! Finds out what became of a story whose answer got lost.

use std::time::Duration;

use jiff::Timestamp;
use tokio::time::{Instant, sleep_until};
use uuid::Uuid;

use super::desk::{Entry, Search, at_stage};
use super::send::gone;
use super::{Account, Engine, GONE};
use crate::domain::{Created, StoryAnswer};
use crate::ports::PortError;
use crate::story_draft::{Draft, DraftStage, SEARCH_DELAY};

/// When to look after the answer got lost. Most stories show up soon, but only
/// the last look, after [`SEARCH_DELAY`], can prove that there is none.
const LOOKS: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(60),
    Duration::from_secs(SEARCH_DELAY.as_secs().unsigned_abs() + 5),
];

/// After Jira was away for longer than all [`LOOKS`].
const NOW: [Duration; 1] = [Duration::ZERO];

/// What a look says.
pub(super) enum Look {
    Settled(StoryAnswer),
    /// Not found, which proves nothing yet.
    TooEarly,
}

impl Engine {
    /// Looks for the story several times, unless someone does that already.
    pub(super) fn seek(&self, id: Uuid, account: Account) {
        self.seek_at(id, account, &LOOKS);
    }

    /// Jira answers. Looks once for each story that the last looks didn't settle.
    pub(in crate::engine) fn seek_again(&self) {
        let open: Vec<(Uuid, Account)> = {
            let state = self.lock();
            let account = &state.whose.account;
            let is_open = |entry: &&Entry| {
                let draft = &entry.draft;
                draft.stage == DraftStage::Sent && !entry.is_sending && draft.account == *account
            };
            let open = state.new_stories.open.iter().filter(is_open);
            open.map(|entry| (entry.draft.id, account.clone()))
                .collect()
        };
        for (id, account) in open {
            self.seek_at(id, account, &NOW);
        }
    }

    fn seek_at(&self, id: Uuid, account: Account, looks: &'static [Duration]) {
        let search = match looks {
            [_] => Search::Once,
            _ => self.end_of(looks).map_or(Search::Once, Search::Until),
        };
        {
            let mut state = self.lock();
            let Some(entry) = state.new_stories.find(id, account.as_ref()) else {
                return;
            };
            if entry.search != Search::Off {
                return;
            }
            entry.search = search;
            self.publish_news(&mut state);
        }
        let engine = self.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = engine.look_often(id, &account, looks) => {}
                () = engine.wait_for_stop() => {}
            }
            engine.change(|state| {
                if let Some(entry) = state.new_stories.find(id, account.as_ref()) {
                    entry.search = Search::Off;
                }
            });
        });
    }

    /// When the last of these looks is.
    fn end_of(&self, looks: &[Duration]) -> Option<Timestamp> {
        let last = looks.last()?;
        self.desk()?.store.now().checked_add(*last).ok()
    }

    async fn look_often(&self, id: Uuid, account: &Account, looks: &[Duration]) {
        let start = Instant::now();
        for after in looks {
            sleep_until(start + *after).await;
            match self.look(account, id).await {
                Ok(Look::Settled(_)) => return,
                Ok(Look::TooEarly) => {}
                Err(why) => tracing::warn!("could not look for a new story: {why}"),
            }
        }
    }

    /// Looks for the story now. An error says why that wasn't possible.
    async fn look(&self, account: &Account, id: Uuid) -> Result<Look, String> {
        let turn = {
            let mut state = self.lock();
            let entry = state.new_stories.find(id, account.as_ref()).ok_or(GONE)?;
            entry.turn.clone()
        };
        let _turn = turn.lock().await;
        let draft = {
            let mut state = self.lock();
            match state.new_stories.find(id, account.as_ref()) {
                Some(entry) => entry.draft.clone(),
                None => return Ok(Look::Settled(gone())),
            }
        };
        if !matches!(draft.stage, DraftStage::Sent | DraftStage::Missing) {
            let text = "This story wasn't sent, so Jira doesn't have it.";
            return Ok(Look::Settled(StoryAnswer::Done(text.into())));
        }
        let desk = self.desk().ok_or(GONE)?;
        // Before the search: only what it finds from then on counts.
        let is_proof = draft.may_be_missing(desk.store.now());
        let found = self.find_story(account, &draft).await;
        if let Some((mark, created)) = found.map_err(|error| error.to_string())? {
            let answer = self
                .finish_story(account, &draft, mark, created, true)
                .await;
            return Ok(Look::Settled(answer));
        }
        if !is_proof {
            return Ok(Look::TooEarly);
        }
        let text = "Jira doesn't show this story, so it probably wasn't created. \
                    You can create it again.";
        let missing = Look::Settled(StoryAnswer::Done(text.into()));
        if draft.stage == DraftStage::Missing {
            return Ok(missing);
        }
        let at_missing = |draft: &Draft| at_stage(draft, DraftStage::Missing);
        let saved = self.save_draft(account, id, at_missing).await;
        let (draft, _) = saved.map_err(|(_, why)| why)?;
        if draft.stage != DraftStage::Missing {
            return Ok(Look::TooEarly);
        }
        Ok(missing)
    }

    /// The story of an earlier try, if there is one. Asks nothing about a draft
    /// that was never sent.
    pub(super) async fn find_story(
        &self,
        account: &Account,
        draft: &Draft,
    ) -> Result<Option<(Uuid, Created)>, PortError> {
        let Some(since) = draft.first_sent_at() else {
            return Ok(None);
        };
        let (project, marks) = (draft.project.clone(), draft.marks());
        self.ask_jira(account, async move |jira| {
            jira.find_created(&project, &marks, since).await
        })
        .await
    }

    pub(super) async fn look_again(
        &self,
        account: &Account,
        id: Uuid,
    ) -> Result<StoryAnswer, String> {
        match self.look(account, id).await? {
            Look::Settled(answer) => Ok(answer),
            Look::TooEarly => {
                self.seek(id, account.clone());
                let text = "It can't be known yet whether there is a story: Jira can take two \
                            minutes to show it. cruisectl goes on looking.";
                Ok(StoryAnswer::Done(text.into()))
            }
        }
    }

    /// The user wants to send a story again that no search found.
    pub(super) async fn create_anyway(
        &self,
        account: &Account,
        id: Uuid,
        confirmed: bool,
    ) -> StoryAnswer {
        let turn = {
            let mut state = self.lock();
            match state.new_stories.find(id, account.as_ref()) {
                Some(entry) => entry.turn.clone(),
                None => return gone(),
            }
        };
        let _turn = turn.lock().await;
        let draft = {
            let mut state = self.lock();
            state
                .new_stories
                .find(id, account.as_ref())
                .map(|entry| entry.draft.clone())
        };
        let Some(draft) = draft else {
            return gone();
        };
        if draft.stage != DraftStage::Missing {
            let text = "It's too early to create this story again, because Jira may still show \
                        it. Look again first.";
            return StoryAnswer::Failed(text.into());
        }
        // The sprint may have started since.
        if !confirmed {
            let public = self.lock().public_question(&draft);
            let made = self.same_note(&draft);
            let made = made.map(|made| format!("{made}\nCreate this one too?"));
            let questions: Vec<String> = made.into_iter().chain(public).collect();
            if !questions.is_empty() {
                return StoryAnswer::NeedsConfirmation(questions.join("\n"));
            }
        }
        // The user agreed to the text when it was sent first.
        self.create_story(account, draft.confirmed()).await
    }
}
