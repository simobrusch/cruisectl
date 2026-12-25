//! What the user has to know about something that Jira has: others may see it than
//! they were told. It stays on disk until somebody has seen it.

use uuid::Uuid;

use super::desk::PostEntry;
use super::{Account, Engine};
use crate::clean::clean;
use crate::domain::{Audience, PostAnswer, PostKind, PostNotice, readers};
use crate::ports::Posted;
use crate::story_draft::{PostDraft, PostState, PostTry};

/// How it ended, for the log.
pub(super) fn end_of(posted: &Posted) -> &'static str {
    match posted {
        Posted::AsSaid => "ok",
        Posted::OtherReaders { .. } => "ok, but others see it now",
        Posted::UnknownReaders { .. } => "ok, but it's unclear who sees it",
    }
}

/// `None` if those see it that the user was told. `done` says what Jira has.
pub(super) fn notice(
    done: &str,
    draft: &PostDraft,
    (mark, told): (Uuid, Option<&Audience>),
    posted: &Posted,
) -> Option<PostNotice> {
    // Others chose the names, so each stays in its line.
    let readers = |who| clean(&readers(who));
    let told = readers(told);
    let (why, comment) = match posted {
        Posted::AsSaid => return None,
        Posted::OtherReaders { now, comment } => {
            let now = readers(now.as_ref());
            let why = format!(
                "But who sees it is different from what you were told. You were told: {told}. \
                 Now: {now}."
            );
            (why, comment)
        }
        Posted::UnknownReaders { comment } => {
            let why = format!(
                "But cruisectl doesn't know who sees it now. You were told: {told}. Look at it in \
                 your browser."
            );
            (why, comment)
        }
    };
    let edited = match &draft.kind {
        PostKind::Edit(id) => Some(id.clone()),
        _ => None,
    };
    Some(PostNotice {
        // The same one again if a crash comes before the draft is gone.
        id: mark,
        key: draft.key.clone(),
        comment: comment.clone().or(edited),
        text: format!("{done} {why}"),
    })
}

impl Engine {
    /// Call this before the draft goes. If the disk doesn't take the notice, the
    /// file of the draft stays in its place.
    pub(super) async fn keep_post_notice(&self, draft: &PostDraft, notice: &PostNotice) {
        let kept = PostDraft {
            id: notice.id,
            opened: None,
            version: Uuid::new_v4(),
            state: PostState::Arrived(notice.clone()),
            tries: Vec::new(),
            is_from_before: false,
            ..draft.clone()
        };
        let saved = self.save_post(&kept).await;
        if let Err(why) = &saved {
            tracing::warn!("who sees a comment has to be looked up again: {why}");
        }
        let mut entry = PostEntry::kept(kept);
        entry.is_on_disk = saved.is_ok();
        self.change(|state| {
            if saved.is_err() {
                let sent = state.posts.draft(draft.id, &draft.account);
                let mut tries = sent.into_iter().flat_map(|sent| sent.tries);
                let one = tries.find(|one| one.mark == notice.id);
                entry.kept_in = one.map(|one| (draft.id, one));
            }
            state.posts.open.retain(|old| old.draft.id != notice.id);
            state.posts.open.push(entry);
        });
    }

    /// The same for a try whose answer got lost.
    pub(super) async fn note_lost_readers(
        &self,
        (draft, one): (&PostDraft, &PostTry),
        done: &str,
        posted: &Posted,
    ) -> Option<PostNotice> {
        let about = (one.mark, one.audience.as_ref());
        let notice = notice(done, draft, about, posted)?;
        let sent = PostDraft {
            input: one.input.clone(),
            ..draft.clone()
        };
        self.keep_post_notice(&sent, &notice).await;
        Some(notice)
    }

    /// Somebody has read it.
    pub(super) async fn was_read(&self, account: &Account, id: Uuid) -> Result<PostAnswer, String> {
        let kept_in = {
            let state = self.lock();
            let entry = state.posts.find(id, account);
            let entry = entry.filter(|entry| entry.draft.notice().is_some());
            entry.map(|entry| entry.kept_in.as_ref().map(|(draft, _)| *draft))
        };
        if let Some(kept_in) = kept_in {
            self.remove_post(id).await?;
            if let Some(draft) = kept_in {
                self.forget_try(account, draft).await?;
            }
        }
        Ok(PostAnswer::Done(String::new()))
    }

    /// The file of the draft was there for a notice too, which somebody has read.
    async fn forget_try(&self, account: &Account, id: Uuid) -> Result<(), String> {
        let turn = self.lock().posts.turn(id, account);
        let _turn = match turn {
            Some(turn) => Some(turn.lock_owned().await),
            None => None,
        };
        let draft = self.lock().posts.draft(id, account);
        match draft {
            Some(draft) => self.save_post(&draft).await,
            None => self.remove_post(id).await,
        }
    }
}
