//! Finds out what became of something whose answer got lost.

use std::time::Duration;

use tokio::time::{Instant, sleep_until};
use uuid::Uuid;

use super::notice::end_of;
use super::{Account, Engine, GONE};
use crate::domain::{PostAnswer, PostKind, PostNotice};
use crate::engine::text::Label;
use crate::ports::{LostPost, PortError, Posted};
use crate::story_draft::{PostDraft, PostState, PostTry};

/// When to look after the answer got lost. Jira shows a comment at once, but the
/// request can still be on its way.
const LOOKS: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
];

/// A try that Jira has, and who sees it.
type There = (PostTry, Posted);

/// One that Jira has.
pub(super) struct Found {
    /// What to say to the user.
    pub text: String,
    /// Whether nothing else is left of the draft.
    pub is_all: bool,
    /// Says so too, if the user has to check who sees it.
    pub notice: Option<PostNotice>,
}

impl Found {
    pub fn into_answer(self) -> PostAnswer {
        match self.notice {
            Some(notice) => PostAnswer::Careful(Box::new(notice)),
            None => PostAnswer::Done(self.text),
        }
    }

    /// For the page of what is left. A small window has room for few notes, and
    /// `:unsent` has all of the notice.
    pub fn into_note(self) -> String {
        self.notice.map_or(self.text, |notice| {
            let key = notice.key;
            format!("{key} has your earlier words, but check who sees them. See :unsent.")
        })
    }
}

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
            let looks = async { while engine.look_often_for_post(&account, id).await {} };
            tokio::select! {
                () = looks => {}
                () = engine.wait_for_stop() => {}
            }
            engine.lock().posts.sought.remove(&id);
        });
    }

    /// Returns whether another try got lost meanwhile, which needs looks of its own.
    async fn look_often_for_post(&self, account: &Account, id: Uuid) -> bool {
        let start = Instant::now();
        for after in LOOKS {
            sleep_until(start + after).await;
            let turn = self.lock().posts.turn(id, account);
            let Some(turn) = turn else {
                return false;
            };
            let _turn = turn.lock_owned().await;
            if let Err(why) = self.look_for_post(account, id).await {
                tracing::warn!("could not look for a comment: {why}");
            }
            let draft = self.lock().posts.draft(id, account);
            if draft.is_none_or(|draft| !draft.is_unclear()) {
                return false;
            }
        }
        let state = self.lock();
        let entry = state.posts.find(id, account);
        entry.is_some_and(|entry| entry.sent_at > start)
    }

    /// Looks once, for a user who wants to go on with it.
    pub(super) async fn look_at_post(&self, account: &Account, id: Uuid) -> Option<Found> {
        let turn = self.lock().posts.turn(id, account)?;
        let _turn = turn.lock_owned().await;
        let found = self.look_for_post(account, id).await;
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
    ) -> Result<Option<Found>, String> {
        let found = self.look_for_post(account, id).await;
        found.map_err(|why| {
            format!("Nothing was sent, because cruisectl couldn't look for the earlier try. {why}")
        })
    }

    /// Looks for every try. Each look settles only the try it was about: other
    /// words are still the user's. The caller has the turn.
    async fn look_for_post(&self, account: &Account, id: Uuid) -> Result<Option<Found>, String> {
        // Before the look: only what it finds from then on counts.
        let (draft, had_time) = {
            let state = self.lock();
            let entry = state.posts.find(id, account).ok_or(GONE)?;
            (entry.draft.clone(), entry.had_time())
        };
        let (mut there, mut missing, mut trouble) = (Vec::new(), Vec::new(), None);
        for one in &draft.tries {
            match self.find_in_jira(account, &draft, one).await {
                Ok(Some(posted)) => there.push((one.clone(), posted)),
                Ok(None) if had_time => missing.push(one.mark),
                Ok(None) => {}
                Err(why) => {
                    trouble = Some(why.to_string());
                    break;
                }
            }
        }
        self.note_trouble(account, id, trouble.clone().filter(|_| had_time));
        let left = after_look(&draft, &there, &missing);
        if !there.is_empty() {
            return Ok(Some(self.found_in_jira(account, left, &there).await));
        }
        if left != draft {
            self.put_post_back(account, left).await;
        }
        trouble.map_or(Ok(None), Err)
    }

    async fn find_in_jira(
        &self,
        account: &Account,
        draft: &PostDraft,
        one: &PostTry,
    ) -> Result<Option<Posted>, PortError> {
        let lost = LostPost {
            key: draft.key.clone(),
            kind: draft.kind.clone(),
            mark: one.mark,
            since: one.first,
            started: one.started,
            audience: one.audience.clone(),
        };
        self.ask_jira(account, async move |jira| jira.find_post(&lost).await)
            .await
    }

    /// The list of unsent ones says why nobody knows more.
    fn note_trouble(&self, account: &Account, id: Uuid, trouble: Option<String>) {
        let is_new = |entry: &super::PostEntry| entry.trouble != trouble;
        if !self.lock().posts.find(id, account).is_some_and(is_new) {
            return;
        }
        self.change(|state| {
            if let Some(entry) = state.posts.find_mut(id, account) {
                entry.trouble = trouble;
            }
        });
    }

    /// `left` is the draft without the tries that are `there`.
    async fn found_in_jira(&self, account: &Account, left: PostDraft, there: &[There]) -> Found {
        let label = Label {
            what: format!("look for {}", left.kind.name()),
            target: Some(left.key.to_string()),
            done: String::new(),
        };
        let is_all = there
            .iter()
            .any(|(one, _)| one.input.says_the_same(&left.input));
        let text = found_text(&left, is_all);
        let mut notice = None;
        for (one, posted) in there {
            let end = match posted {
                Posted::AsSaid => "ok, Jira has it",
                posted => end_of(posted),
            };
            self.change(|state| state.log_action(&label, end));
            let noted = self.note_lost_readers((&left, one), &text, posted);
            notice = noted.await.or(notice);
        }
        if is_all {
            self.finish_post(left.id).await;
        } else {
            self.put_post_back(account, left).await;
        }
        Found {
            text,
            is_all,
            notice,
        }
    }
}

/// What a look has found out.
fn after_look(draft: &PostDraft, there: &[There], missing: &[Uuid]) -> PostDraft {
    let is_there = |one: &&PostTry| there.iter().any(|(x, _)| x.mark == one.mark);
    let tries = draft.tries.iter().filter(|one| !is_there(one));
    let tries = tries.map(|one| PostTry {
        is_missing: one.is_missing || missing.contains(&one.mark),
        ..one.clone()
    });
    let is_missing = draft.state == PostState::Sent && missing.contains(&draft.mark);
    PostDraft {
        tries: tries.collect(),
        state: if is_missing {
            PostState::Missing
        } else {
            draft.state.clone()
        },
        ..draft.clone()
    }
}

fn found_text(draft: &PostDraft, is_all: bool) -> String {
    let what = match draft.kind {
        PostKind::Time => "your logged time",
        PostKind::Edit(_) => "your change",
        PostKind::Comment | PostKind::Reply(_) => "your comment",
    };
    let there = format!("Jira's answer got lost, but {} has {what}.", draft.key);
    if is_all {
        there
    } else {
        format!("{there} What you changed since is kept on its own.")
    }
}
