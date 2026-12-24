//! Finds out what became of something whose answer got lost.

use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use tokio::time::{Instant, sleep_until};
use uuid::Uuid;

use super::{Account, Engine, GONE};
use crate::domain::PostKind;
use crate::engine::text::Label;
use crate::ports::LostPost;
use crate::story_draft::{PostDraft, PostState};

/// When to look after the answer got lost. Jira shows a comment at once, but the
/// request can still be on its way.
const LOOKS: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
/// A request is over by then, so what Jira doesn't show now was never sent.
const PROOF: Duration = Duration::from_secs(45);

impl Engine {
    /// Looks for all of them, after a start.
    pub(super) fn seek_all_posts(&self) {
        let lost = self.lock().posts.unclear(None);
        for (id, account) in lost {
            self.seek_post(id, account);
        }
    }

    /// Jira answers. Looks for each one that no look has settled.
    pub(in crate::engine) fn seek_posts(&self) {
        let lost = {
            let state = self.lock();
            state.posts.unclear(Some(&state.whose.account))
        };
        for (id, account) in lost {
            self.seek_post(id, account);
        }
    }

    /// Looks several times, unless someone does that already.
    pub(super) fn seek_post(&self, id: Uuid, account: Account) {
        {
            let mut state = self.lock();
            if state.posts.find(id, &account).is_none() || !state.posts.sought.insert(id) {
                return;
            }
        }
        let engine = self.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = engine.look_often_for_post(&account, id) => {}
                () = engine.wait_for_stop() => {}
            }
            engine.lock().posts.sought.remove(&id);
        });
    }

    async fn look_often_for_post(&self, account: &Account, id: Uuid) {
        let start = Instant::now();
        for after in LOOKS {
            sleep_until(start + after).await;
            let turn = self.lock().posts.turn(id, account);
            let Some(turn) = turn else {
                return;
            };
            let _turn = turn.lock_owned().await;
            match self.look_for_post(account, id, after >= PROOF).await {
                Ok(None) => {}
                Ok(Some(_)) => return,
                Err(why) => tracing::warn!("could not look for a comment: {why}"),
            }
            let draft = self.lock().posts.draft(id, account);
            if draft.is_none_or(|draft| draft.state != PostState::Sent) {
                return;
            }
        }
    }

    /// Looks once, for a user who wants to go on with it. Returns what to say if
    /// Jira has it.
    pub(super) async fn look_at_post(&self, account: &Account, id: Uuid) -> Option<String> {
        let turn = self.lock().posts.turn(id, account)?;
        let _turn = turn.lock_owned().await;
        let found = self.settle_post(account, id).await;
        found.unwrap_or_else(|why| {
            tracing::warn!("could not look for a comment: {why}");
            None
        })
    }

    /// The same for somebody who has the turn. The error says that nothing is
    /// known. Asks nothing about one that was never sent.
    pub(super) async fn settle_post(
        &self,
        account: &Account,
        id: Uuid,
    ) -> Result<Option<String>, String> {
        let found = self.look_for_post(account, id, false).await;
        found.map_err(|why| {
            format!("Nothing was sent, because cruisectl couldn't look for the earlier try. {why}")
        })
    }

    /// If `is_late`, or if it was sent long ago, a look that finds nothing
    /// settles it too. The caller has the turn.
    async fn look_for_post(
        &self,
        account: &Account,
        id: Uuid,
        is_late: bool,
    ) -> Result<Option<String>, String> {
        let draft = self.lock().posts.draft(id, account).ok_or(GONE)?;
        let Some(sent) = &draft.sent else {
            return Ok(None);
        };
        // Before the look: only what it finds from then on counts.
        let age = Timestamp::now().duration_since(sent.last);
        let is_proof = is_late || age >= SignedDuration::try_from(PROOF).unwrap_or_default();
        let lost = LostPost {
            key: draft.key.clone(),
            kind: draft.kind.clone(),
            mark: draft.mark,
            since: sent.first,
            started: sent.started,
        };
        let found = self
            .ask_jira(account, async move |jira| jira.find_post(&lost).await)
            .await
            .map_err(|error| error.to_string())?;
        if found {
            return Ok(Some(self.found_in_jira(&draft).await));
        }
        if is_proof && draft.state == PostState::Sent {
            let missing = PostDraft {
                state: PostState::Missing,
                ..draft
            };
            self.put_post_back(account, missing).await;
        }
        Ok(None)
    }

    /// What the user changed since that try stays here, on its own.
    async fn found_in_jira(&self, draft: &PostDraft) -> String {
        let label = Label {
            what: format!("look for {}", draft.kind.name()),
            target: Some(draft.key.to_string()),
            done: String::new(),
        };
        let is_same = |sent: &crate::story_draft::SentPost| sent.input.says_the_same(&draft.input);
        let is_same = draft.sent.as_ref().is_some_and(is_same);
        self.change(|state| state.log_action(&label, "ok, Jira has it"));
        let found = format!(
            "Jira's answer got lost, but {} has {}.",
            draft.key,
            match draft.kind {
                PostKind::Time => "your logged time",
                PostKind::Edit(_) => "your change",
                PostKind::Comment | PostKind::Reply(_) => "your comment",
            }
        );
        if is_same {
            self.finish_post(draft.id).await;
            return found;
        }
        let rest = PostDraft {
            id: Uuid::new_v4(),
            mark: Uuid::new_v4(),
            version: Uuid::new_v4(),
            state: PostState::Writing,
            sent: None,
            ..draft.clone()
        };
        let saved = self.save_post(&rest).await;
        self.change(|state| {
            let mut entry = super::PostEntry::kept(rest);
            entry.is_on_disk = saved.is_ok();
            state.posts.open.push(entry);
        });
        // Without the new one on disk, the old one has to stay there.
        if saved.is_ok() {
            self.finish_post(draft.id).await;
        } else {
            self.change(|state| state.posts.remove(draft.id));
        }
        format!("{found} What you changed since is kept on its own.")
    }
}
