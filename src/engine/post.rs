//! Comments and logged time, from the first typed letter until Jira has them.
//!
//! What was typed is on disk before Jira gets it. Jira would take the same
//! comment twice, so after a lost answer a look at the story comes first, and
//! only the user sends it again. No agent has a way to here.

mod check;
mod desk;
mod found;
mod keep;
mod send;
mod settle;

use uuid::Uuid;

pub use self::desk::Posts;
use self::desk::{PostEntry, new_draft};
use super::Engine;
use super::create::{Account, on_disk};
use super::text::SLOW_DISK;
use super::trouble::Source;
use crate::domain::{PostAnswer, PostForm, PostKind, PostPage, PostRequest, StoryKey};
use crate::ports::{OpenPost, PortError};
use crate::story_draft::{PostDraft, PostState};

const NO_DRAFTS: &str = "Comments can't be written here.";
const GONE: &str = "This isn't here any more. Jira has it, or it was thrown away.";
const IS_SENT: &str = "This is on its way to Jira. Try again in a moment.";
const STILL_UNCLEAR: &str = "Jira's answer got lost, and it's too early to say whether Jira has \
                             this. cruisectl goes on looking, and your text stays here.";
const MISSING: &str = "Jira doesn't show this, so it probably wasn't sent. You can send it again.";
const CHANGED_ELSEWHERE: &str =
    "This was changed in another window meanwhile, so it was not thrown away.";

impl Engine {
    /// Reads what is left from before.
    pub(super) async fn load_posts(&self) {
        let Some(desk) = self.desk() else {
            return;
        };
        let store = desk.posts.clone();
        let read = on_disk(move || store.all()).await;
        let (posts, problems) = read.unwrap_or_else(|why| (Vec::new(), vec![why]));
        self.change(|state| {
            state.trouble.add(Source::Posts, problems);
            state.posts.open = posts.into_iter().map(PostEntry::kept).collect();
        });
        self.gather_posts().await;
        self.seek_all_posts();
    }

    /// Does what the user wants with a comment or with logged time. `account` is
    /// whose data they saw.
    pub async fn post(&self, account: Account, request: PostRequest) -> PostAnswer {
        if self.desk().is_none() {
            return PostAnswer::Failed(NO_DRAFTS.into());
        }
        let result = match request {
            PostRequest::Start { key, kind } => self.start_post(&account, &key, &kind).await,
            PostRequest::Open { id } => self.open_post(&account, id).await,
            PostRequest::Keep(typed) => Ok(self.keep_post(&account, &typed).await),
            PostRequest::Send { post, agreed } => Ok(self.send_post(&account, &post, agreed).await),
            PostRequest::Drop { id, seen } => self.drop_post(&account, id, &seen).await,
        };
        result.unwrap_or_else(PostAnswer::Failed)
    }

    async fn start_post(
        &self,
        account: &Account,
        key: &StoryKey,
        kind: &PostKind,
    ) -> Result<PostAnswer, String> {
        // A closed window can have left a text for it.
        self.gather_posts().await;
        let before = self.lock().posts.left(key, kind, account);
        if let Some(id) = before {
            return self.open_post(account, id).await;
        }
        let open = self.read_post(account, key, kind).await;
        let open = open.map_err(|error| error.to_string())?;
        let draft = new_draft(account, key, kind, &open);
        let page = page(&draft, open.form.clone());
        let mut entry = PostEntry::new(draft);
        entry.form = Some(open.form);
        self.lock().posts.open.push(entry);
        Ok(PostAnswer::Page(Box::new(page)))
    }

    /// Goes on with one from before. The user's text is worth more than the
    /// newest answer of Jira.
    async fn open_post(&self, account: &Account, id: Uuid) -> Result<PostAnswer, String> {
        if self.lock().posts.is_sending(id) {
            return Err(IS_SENT.into());
        }
        if let Some(done) = self.look_at_post(account, id).await {
            return Ok(PostAnswer::Done(done));
        }
        let draft = self.lock().posts.draft(id, account).ok_or(GONE)?;
        if draft.state == PostState::Sent {
            return Err(STILL_UNCLEAR.into());
        }
        let mut notes = Vec::new();
        match &draft.state {
            PostState::Refused(why) => notes.push(why.clone()),
            PostState::Missing => notes.push(MISSING.into()),
            PostState::Writing | PostState::Sent => {}
        }
        let form = match self.read_post(account, &draft.key, &draft.kind).await {
            Ok(open) => self.with_news(account, id, open),
            Err(why) => {
                notes.push(format!("cruisectl couldn't ask Jira about it: {why}"));
                PostForm {
                    audience: draft.audience.clone(),
                    ..PostForm::default()
                }
            }
        };
        notes.extend(form.notes);
        let draft = self.lock().posts.draft(id, account).ok_or(GONE)?;
        let found = self.found_post(&draft).await;
        Ok(PostAnswer::Page(Box::new(PostPage {
            is_kept: true,
            found,
            ..page(&draft, PostForm { notes, ..form })
        })))
    }

    /// The user gets to see who reads it now. The comment stays as it was opened:
    /// only then is a change of somebody else noticed.
    fn with_news(&self, account: &Account, id: Uuid, open: OpenPost) -> PostForm {
        if let Some(entry) = self.lock().posts.find_mut(id, account) {
            entry.draft.audience.clone_from(&open.form.audience);
            entry.form = Some(open.form.clone());
        }
        open.form
    }

    pub(super) async fn read_post(
        &self,
        account: &Account,
        key: &StoryKey,
        kind: &PostKind,
    ) -> Result<OpenPost, PortError> {
        let (key, kind) = (key.clone(), kind.clone());
        self.ask_jira(account, async move |jira| jira.open_post(&key, &kind).await)
            .await
    }

    /// `seen` are the versions that the window knows. It has asked the user.
    async fn drop_post(
        &self,
        account: &Account,
        id: Uuid,
        seen: &[Uuid],
    ) -> Result<PostAnswer, String> {
        let turn = self.lock().posts.turn(id, account).ok_or(GONE)?;
        let _turn = turn.lock_owned().await;
        let draft = self.lock().posts.draft(id, account).ok_or(GONE)?;
        if draft.state == PostState::Sent {
            return Err(IS_SENT.into());
        }
        if !seen.contains(&draft.version) {
            return Err(CHANGED_ELSEWHERE.into());
        }
        self.remove_post(id).await?;
        self.drop_post_texts(id).await;
        Ok(PostAnswer::Done(String::new()))
    }

    pub(super) async fn save_post(&self, draft: &PostDraft) -> Result<(), String> {
        let desk = self.desk().ok_or(NO_DRAFTS)?;
        let (store, draft) = (desk.posts.clone(), draft.clone());
        let saved = on_disk(move || store.save(&draft)).await;
        saved.unwrap_or_else(|_| Err(SLOW_DISK.into()))
    }

    /// The caller has its turn.
    pub(super) async fn remove_post(&self, id: Uuid) -> Result<(), String> {
        let desk = self.desk().ok_or(NO_DRAFTS)?;
        let store = desk.posts.clone();
        on_disk(move || store.remove(id)).await??;
        self.change(|state| state.posts.remove(id));
        Ok(())
    }
}

fn page(draft: &PostDraft, form: PostForm) -> PostPage {
    PostPage {
        id: draft.id,
        key: draft.key.clone(),
        kind: draft.kind.clone(),
        version: draft.version,
        form,
        input: draft.input.clone(),
        is_kept: false,
        found: None,
    }
}
