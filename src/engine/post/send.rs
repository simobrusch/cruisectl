//! The way to Jira: save, check, ask, send.

use jiff::Timestamp;
use uuid::Uuid;

use super::check::{Ready, Why, question, ready};
use super::desk::Asked;
use super::{Account, Engine, GONE, STILL_UNCLEAR};
use crate::domain::{PostAnswer, PostForm, PostKind, TypedPost};
use crate::engine::failure::Failure;
use crate::engine::text::{ACCOUNT_CHANGED, OFFLINE, STOPPING, not_logged, one_line};
use crate::ports::{NewPost, NotPosted, OpenedComment, PortError};
use crate::story_draft::{PostDraft, PostState, SentPost};

const ASKED: &str = "Not sent: you have to decide something first.";
const LOST: &str = "Jira's answer got lost, so it's unclear whether it has this. cruisectl looks \
                    for it, and your text stays here until then.";

impl Engine {
    /// Sends it and returns once Jira has answered.
    pub(super) async fn send_post(
        &self,
        account: &Account,
        typed: &TypedPost,
        agreed: Option<Uuid>,
    ) -> PostAnswer {
        // Whatever happens next, the text is safe.
        let kept = match self.take_post(account, typed).await {
            Ok(kept) => kept,
            Err((id, why)) => return PostAnswer::NotSent { id, why },
        };
        let id = kept.draft.id;
        if let Some(why) = kept.moved {
            return PostAnswer::NotSent { id, why };
        }
        let sent = self.try_post(account, id, agreed).await;
        sent.unwrap_or_else(|why| PostAnswer::NotSent { id, why })
    }

    /// The caller has the turn, and the text is on disk.
    async fn try_post(
        &self,
        account: &Account,
        id: Uuid,
        agreed: Option<Uuid>,
    ) -> Result<PostAnswer, String> {
        if let Some(why) = self.post_objection(account) {
            return Err(why.into());
        }
        // The answer to an earlier try got lost: look first.
        if let Some(done) = self.settle_post(account, id).await? {
            return Ok(PostAnswer::Done(done));
        }
        let draft = self.lock().posts.draft(id, account).ok_or(GONE)?;
        if draft.state == PostState::Sent {
            return Err(STILL_UNCLEAR.into());
        }
        let (form, base) = self.form_of_post(account, &draft).await?;
        if let Some(base) = base {
            return self.ask_to_replace(account, id, &form, base);
        }
        let asked = self.lock().take_asked(account, id, agreed);
        let draft = self.lock().posts.draft(id, account).ok_or(GONE)?;
        let ready = ready(&draft, &form)?;
        if asked {
            Ok(self.send_ready(account, &draft, &form, ready).await)
        } else {
            Ok(self.ask_about(account, &draft, &form, &ready, Why::default()))
        }
    }

    fn post_objection(&self, account: &Account) -> Option<&'static str> {
        let state = self.lock();
        match () {
            () if state.whose.account != *account => Some(ACCOUNT_CHANGED),
            () if state.stop.is_on => Some(STOPPING),
            () if state.offline => Some(OFFLINE),
            () => None,
        }
    }

    /// What Jira said about it. The second part is the comment as it is now, if
    /// nobody knows any more how it was when the user opened it.
    async fn form_of_post(
        &self,
        account: &Account,
        draft: &PostDraft,
    ) -> Result<(PostForm, Option<OpenedComment>), String> {
        let known = self
            .lock()
            .posts
            .find(draft.id, account)
            .and_then(|x| x.form.clone());
        let is_whole = draft.opened.is_some() || !matches!(draft.kind, PostKind::Edit(_));
        if let Some(form) = known.filter(|_| is_whole) {
            return Ok((form, None));
        }
        let open = self.read_post(account, &draft.key, &draft.kind).await;
        let open = open.map_err(|error| error.to_string())?;
        let base = open.opened.clone().filter(|_| !is_whole);
        if let Some(entry) = self.lock().posts.find_mut(draft.id, account) {
            entry.draft.audience.clone_from(&open.form.audience);
            entry.form = Some(open.form.clone());
        }
        Ok((open.form, base))
    }

    fn ask_to_replace(
        &self,
        account: &Account,
        id: Uuid,
        form: &PostForm,
        now: OpenedComment,
    ) -> Result<PostAnswer, String> {
        let draft = self.lock().posts.draft(id, account).ok_or(GONE)?;
        let on_top = PostDraft {
            opened: Some(now.clone()),
            ..draft
        };
        let ready = ready(&on_top, form)?;
        let why = Why {
            changed: Some(now),
            ..Why::default()
        };
        Ok(self.ask_about(account, &on_top, form, &ready, why))
    }

    fn ask_about(
        &self,
        account: &Account,
        draft: &PostDraft,
        form: &PostForm,
        ready: &Ready,
        why: Why,
    ) -> PostAnswer {
        let id = draft.id;
        let question = question(draft, form, ready, &why);
        let asked = Asked::about(draft, why.changed);
        let agree = asked.number;
        if let Some(entry) = self.lock().posts.find_mut(id, account) {
            entry.asked = Some(asked);
        }
        PostAnswer::Ask {
            id,
            question,
            agree,
        }
    }

    async fn send_ready(
        &self,
        account: &Account,
        draft: &PostDraft,
        form: &PostForm,
        ready: Ready,
    ) -> PostAnswer {
        let id = draft.id;
        let now = Timestamp::now();
        let sent = SentPost {
            input: draft.input.clone(),
            first: draft.sent.as_ref().map_or(now, |sent| sent.first),
            last: now,
            started: ready.started(),
        };
        let on_its_way = PostDraft {
            state: PostState::Sent,
            sent: Some(sent),
            ..draft.clone()
        };
        if let Err(why) = self.save_post(&on_its_way).await {
            return PostAnswer::NotSent { id, why };
        }
        let log = {
            let mut state = self.lock();
            if let Some(entry) = state.posts.find_mut(id, account) {
                entry.draft = on_its_way;
                (entry.is_sending, entry.is_on_disk) = (true, true);
            }
            let log = state.next_id();
            state.log_start(log, &ready.label);
            self.publish(&mut state);
            log
        };
        let result = self.send_noted_post(account, log, &ready.post).await;
        let end = match &result {
            Ok(()) => "ok".into(),
            Err(NotPosted::Audience(_) | NotPosted::Changed(_)) => ASKED.into(),
            Err(NotPosted::Error(PortError::NoAnswer(_) | PortError::Other(_))) => {
                "Jira's answer got lost".into()
            }
            Err(NotPosted::Error(error)) => one_line(&error.to_string()),
        };
        self.change(|state| {
            state.log_end(log, &ready.label, &end);
            if let Some(entry) = state.posts.find_mut(id, account) {
                entry.is_sending = false;
            }
        });
        self.post_answered(account, draft, form, &ready, result)
            .await
    }

    /// Sends it once its log entry is on disk.
    async fn send_noted_post(
        &self,
        account: &Account,
        log: u64,
        post: &NewPost,
    ) -> Result<(), NotPosted> {
        match self.note(log).await {
            Ok(()) => {}
            Err(Failure::NotLogged(why)) => {
                return Err(PortError::NotSent(not_logged(&why)).into());
            }
            Err(_) => return Err(PortError::NotSent(STOPPING.into()).into()),
        }
        let post = post.clone();
        let sent = self.ask_jira(account, async move |jira| match jira.post(&post).await {
            Err(NotPosted::Error(error)) => Err(error),
            sent => Ok(sent),
        });
        sent.await?
    }

    /// `draft` is as it was before it was sent.
    async fn post_answered(
        &self,
        account: &Account,
        draft: &PostDraft,
        form: &PostForm,
        ready: &Ready,
        result: Result<(), NotPosted>,
    ) -> PostAnswer {
        let id = draft.id;
        let error = match result {
            Ok(()) => {
                self.finish_post(id).await;
                return PostAnswer::Done(ready.label.done.clone());
            }
            Err(NotPosted::Error(PortError::NoAnswer(_) | PortError::Other(_))) => {
                self.seek_post(id, account.clone());
                return PostAnswer::Failed(LOST.into());
            }
            Err(error) => error,
        };
        let back = match &error {
            NotPosted::Error(error) => PostState::Refused(error.to_string()),
            _ => draft.state.clone(),
        };
        // An earlier try can still be lost, so `sent` is as before.
        let back = PostDraft {
            state: back,
            ..draft.clone()
        };
        self.put_post_back(account, back.clone()).await;
        match error {
            NotPosted::Error(error) => PostAnswer::NotSent {
                id,
                why: error.to_string(),
            },
            NotPosted::Changed(now) => {
                let asked = self.ask_to_replace(account, id, form, now);
                asked.unwrap_or_else(|why| PostAnswer::NotSent { id, why })
            }
            NotPosted::Audience(audience) => {
                let now = PostDraft { audience, ..back };
                self.put_post_back(account, now.clone()).await;
                let why = Why {
                    has_other_readers: true,
                    ..Why::default()
                };
                self.ask_about(account, &now, form, ready, why)
            }
        }
    }

    /// Jira surely doesn't have it.
    pub(super) async fn put_post_back(&self, account: &Account, draft: PostDraft) {
        let saved = self.save_post(&draft).await;
        if let Err(why) = &saved {
            // The disk still says that it was sent. Then the next start looks for
            // it first, which is safe.
            tracing::warn!("could not save the state of a comment: {why}");
        }
        self.change(|state| {
            if let Some(entry) = state.posts.find_mut(draft.id, account) {
                entry.draft = draft;
            }
        });
    }

    /// Jira has it.
    pub(super) async fn finish_post(&self, id: Uuid) {
        if let Err(why) = self.remove_post(id).await {
            // The next start finds it in Jira.
            tracing::warn!("a sent comment stays on disk: {why}");
            self.change(|state| state.posts.remove(id));
        }
    }
}

impl crate::engine::state::State {
    /// Whether the user said yes to the last question about this text. What it
    /// was about is taken over.
    fn take_asked(&mut self, account: &Account, id: Uuid, agreed: Option<Uuid>) -> bool {
        let Some(entry) = self.posts.find_mut(id, account) else {
            return false;
        };
        let asked = entry.asked.take();
        let is_it = |asked: &Asked| {
            Some(asked.number) == agreed
                && asked.input == entry.draft.input
                && (asked.audience == entry.draft.audience)
        };
        let Some(asked) = asked.filter(is_it) else {
            return false;
        };
        if asked.replaces.is_some() {
            entry.draft.opened = asked.replaces;
        }
        true
    }
}
