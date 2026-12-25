//! New stories: from the first typed letter until Jira has them.
//!
//! The draft of a story is on disk before Jira gets it, and stays there until
//! Jira surely has the story. Jira would take the same story twice, so after a
//! lost answer nothing is sent again before a search has found nothing. A window
//! only sends a draft that the engine knows, with the text that it knows.

mod ai;
mod claim;
mod desk;
mod finish;
mod found;
mod keep;
mod known;
mod send;
mod settle;

use std::sync::Arc;

use uuid::Uuid;

use self::claim::Claimed;
pub(super) use self::claim::Typed;
pub(super) use self::desk::on_disk;
pub use self::desk::{Desk, Entries};
use self::desk::{Entry, input};
pub(super) use self::found::{Left, end_aside, known, remove_texts, set_aside};
use super::Engine;
use super::core::CALL_LIMIT;
use super::state::State;
use super::sync::{Feed, fetch};
use super::text::{ACCOUNT_CHANGED, SLOW_DISK, STOPPING};
use super::trouble::Source;
use crate::domain::{
    FoundText, JiraAccount, KnownDraft, KnownText, StoryAnswer, StoryForm, StoryPage, StoryRequest,
};
use crate::ports::{Jira, PortError};
use crate::story_draft::{Draft, DraftStage, Removal};

pub(super) const NO_DRAFTS: &str = "Stories can't be written here.";
const GONE: &str = "This story isn't here any more. It was thrown away, or Jira has it.";
const IS_SENT: &str = "This story is on its way to Jira, so it can't be changed now.";
const CHANGED_ELSEWHERE: &str =
    "This story was changed in another window meanwhile, so it was not thrown away.";
const LOGIN_CHANGED: &str = "The login changed meanwhile.";

pub(super) type Account = Option<JiraAccount>;

impl Engine {
    /// Drafts are kept there from now on. Reads those from before.
    pub async fn keep_drafts(&self, desk: Desk) {
        let store = desk.store.clone();
        if self.set_desk(desk).is_err() {
            return;
        }
        let found = on_disk(move || {
            let drafts = store.all().map_err(|error| error.to_string())?;
            let finished = store.finished().map_err(|error| error.to_string());
            let texts = store.texts().map_err(|error| error.to_string());
            Ok((drafts, finished, texts))
        });
        let found = found.await.and_then(|found| found);
        let sent: Vec<(Uuid, Account)> = {
            let mut state = self.lock();
            match found {
                Ok((found, finished, texts)) => {
                    state.load_texts(texts);
                    state.new_stories.is_unread = finished.is_err();
                    match finished {
                        Ok(finished) => state.new_stories.finished = finished,
                        Err(why) => state.trouble.add(Source::Finished, [why]),
                    }
                    let unreadable = found.unreadable.iter().map(ToString::to_string);
                    state.trouble.add(Source::Drafts, unreadable);
                    let entry = |draft| Entry {
                        is_kept: true,
                        ..Entry::new(ai::after_a_crash(draft), None)
                    };
                    state.new_stories.open = found.drafts.into_iter().map(entry).collect();
                }
                Err(why) => {
                    state.new_stories.is_unread = true;
                    state.trouble.add(Source::Drafts, [why]);
                }
            }
            self.publish(&mut state);
            let drafts = state.new_stories.open.iter().map(|entry| &entry.draft);
            let sent = drafts.filter(|draft| draft.stage == DraftStage::Sent);
            sent.map(|draft| (draft.id, draft.account.clone()))
                .collect()
        };
        // First, since a text of an editor can belong to an edit.
        self.load_edits().await;
        self.load_posts().await;
        self.gather_texts().await;
        self.drop_sent_texts().await;
        for (id, account) in sent {
            self.seek(id, account);
        }
    }

    /// Does what the user wants with a new story. `account` is whose data they saw.
    pub async fn new_story(&self, account: Account, request: StoryRequest) -> StoryAnswer {
        if self.desk().is_none() {
            return StoryAnswer::Failed(NO_DRAFTS.into());
        }
        let result = match request {
            StoryRequest::Start { sprint } => self.start_story(&account, sprint).await,
            StoryRequest::Kind {
                id,
                typing,
                input,
                kind,
            } => {
                let typed = Typed {
                    input: &input,
                    typing: &typing,
                };
                self.change_kind(&account, id, typed, &kind).await
            }
            StoryRequest::Open { id } => self.open_story(&account, id).await,
            StoryRequest::Keep { id, typing, input } => {
                let typed = Typed {
                    input: &input,
                    typing: &typing,
                };
                Ok(self.keep(&account, id, typed).await)
            }
            StoryRequest::Send {
                id,
                typing,
                input,
                agreed,
                confirmed,
            } => {
                let typed = Typed {
                    input: &input,
                    typing: &typing,
                };
                let asked = send::Asked { agreed, confirmed };
                Ok(self.send_story(&account, id, typed, asked).await)
            }
            StoryRequest::LookAgain { id } => self.look_again(&account, id).await,
            StoryRequest::CreateAnyway { id, confirmed } => {
                Ok(self.create_anyway(&account, id, confirmed).await)
            }
            StoryRequest::Drop {
                id,
                seen,
                known,
                texts,
            } => {
                let known = (known, &*texts);
                self.drop_story(&account, id, seen, known).await
            }
            StoryRequest::Edit { .. } | StoryRequest::Shown { .. } => Err(NO_DRAFTS.into()),
            StoryRequest::Ai(request) => self.ask_ai(&account, request).await,
        };
        result.unwrap_or_else(StoryAnswer::Failed)
    }

    async fn start_story(
        &self,
        account: &Account,
        sprint: Option<u64>,
    ) -> Result<StoryAnswer, String> {
        let form = self.form(account, None, None).await;
        let form = form.map_err(|error| error.to_string())?;
        let (template, notes) = self.template(&form).await?;
        let mut draft = Draft::new(&form.project, &form.kind, &template);
        draft.sprint = sprint;
        draft.account.clone_from(account);
        let draft = naming_fields(&draft, &form);
        let page = page(&draft, form, notes);
        let entry = Entry::new(draft, Some(template.text));
        self.lock().new_stories.open.push(entry);
        Ok(page)
    }

    /// Takes the template of the new work type, but never over a text that the
    /// user wrote.
    async fn change_kind(
        &self,
        account: &Account,
        id: Uuid,
        typed: Typed<'_>,
        kind: &str,
    ) -> Result<StoryAnswer, String> {
        let form = self
            .form(account, Some(&typed.input.project), Some(kind))
            .await;
        let form = form.map_err(|error| error.to_string())?;
        let (template, notes) = self.template(&form).await?;
        let claim = match self.claim(account, id, typed).await {
            Claimed::Draft(claim) => claim,
            Claimed::Created(why) => return Err(why),
        };
        let id = claim.id;
        if claim.moved.is_some() {
            let saved = self.save_draft(account, id, |draft| typed.in_draft(draft));
            let _ = saved.await.map_err(|(_, why)| why)?;
        }
        let mut state = self.lock();
        let entry = state.new_stories.find(id, account.as_ref()).ok_or(GONE)?;
        if entry.draft.stage == DraftStage::Sent {
            return Err(IS_SENT.into());
        }
        // Values that the new work type doesn't take stay, for the way back.
        let mut draft = naming_fields(&typed.in_draft(&entry.draft), &form);
        if draft.kind != form.kind {
            // The user has something of their own in mind.
            draft = draft.left_by_ai(None);
            draft.kind.clone_from(&form.kind);
        }
        let text = &typed.input.text;
        if entry.template.as_ref() == Some(text) || text.trim().is_empty() {
            draft.text.clone_from(&template.text);
            draft.sections.clone_from(&template.sections);
            entry.template = Some(template.text);
        }
        if draft.title.trim().is_empty() {
            draft.title = template.title_prefix;
        }
        entry.draft = draft.clone();
        let notes = claim.moved.into_iter().chain(notes);
        Ok(page(&draft, form, notes.collect()))
    }

    async fn open_story(&self, account: &Account, id: Uuid) -> Result<StoryAnswer, String> {
        let draft = {
            let mut state = self.lock();
            let entry = state.new_stories.find(id, account.as_ref()).ok_or(GONE)?;
            if entry.is_sending || entry.draft.stage == DraftStage::Sent {
                return Err(IS_SENT.into());
            }
            if entry.ai.is_some() {
                return Err(ai::STILL_WRITES.into());
            }
            entry.draft.clone()
        };
        let place = (!draft.is_unplaced()).then_some((&*draft.project, &*draft.kind));
        let (project, kind) = place.unzip();
        // The user's text is worth more than the form.
        let (draft, form, notes) = match self.form(account, project, kind).await {
            Ok(form) => {
                let (draft, notes) = self.with_form(account, &draft, &form).await?;
                (draft, form, notes)
            }
            Err(error) => {
                let note = format!("cruisectl doesn't know what Jira wants for it: {error}");
                let form = form_without_jira(&draft);
                (draft, form, vec![note])
            }
        };
        let doubt = draft.doubt.clone();
        let refused = match &draft.stage {
            DraftStage::Refused(why) => Some(why.clone()),
            _ => None,
        };
        let found = self.found_text(&draft).await;
        let ai = ai::notes(&draft);
        let notes = refused.into_iter().chain(doubt).chain(ai).chain(notes);
        let notes = notes.collect();
        Ok(page_with(&draft, form, notes, found))
    }

    /// The draft now that it is open. A note that nobody could place gets its
    /// project and its template.
    async fn with_form(
        &self,
        account: &Account,
        draft: &Draft,
        form: &StoryForm,
    ) -> Result<(Draft, Vec<String>), String> {
        let (template, notes) = if draft.is_unplaced() {
            let (template, notes) = self.template(form).await?;
            (Some(template), notes)
        } else {
            (None, Vec::new())
        };
        let mut state = self.lock();
        let Some(entry) = state.new_stories.find(draft.id, account.as_ref()) else {
            return Ok((draft.clone(), notes));
        };
        if let Some(template) = template.filter(|_| entry.ai.is_none() && entry.draft.is_unplaced())
        {
            entry.draft = entry.draft.placed(&form.project, &form.kind, &template);
        }
        entry.draft = naming_fields(&entry.draft, form);
        Ok((entry.draft.clone(), notes))
    }

    /// `seen` are the versions that a window with the form knows, and `known` is what
    /// the user has read about it and about texts of their editor.
    async fn drop_story(
        &self,
        account: &Account,
        id: Uuid,
        seen: Option<Vec<Uuid>>,
        known: (Option<KnownDraft>, &[KnownText]),
    ) -> Result<StoryAnswer, String> {
        let turn = {
            let mut state = self.lock();
            let entry = state.new_stories.find(id, account.as_ref()).ok_or(GONE)?;
            if entry.is_sending {
                return Err(IS_SENT.into());
            }
            if entry.ai.is_some() {
                return Err(ai::STILL_WRITES.into());
            }
            entry.turn.clone()
        };
        let _turn = turn.lock().await;
        if self.settle_late_save(account, id).await.is_err() {
            return Err(SLOW_DISK.into());
        }
        loop {
            let dropped = self.try_drop(account, id, seen.as_deref(), known).await;
            if let Some(answer) = dropped? {
                return Ok(answer);
            }
        }
    }

    /// `None` if an editor has saved a text at this moment. The caller has the turn.
    async fn try_drop(
        &self,
        account: &Account,
        id: Uuid,
        seen: Option<&[Uuid]>,
        (known, texts): (Option<KnownDraft>, &[KnownText]),
    ) -> Result<Option<StoryAnswer>, String> {
        let draft = {
            let mut state = self.lock();
            let entry = state.new_stories.find(id, account.as_ref()).ok_or(GONE)?;
            if let Some(seen) = seen {
                if entry.draft.stage == DraftStage::Sent {
                    return Err(IS_SENT.into());
                }
                if !seen.contains(&entry.draft.version) {
                    return Err(CHANGED_ELSEWHERE.into());
                }
            }
            (entry.draft.clone(), entry.is_kept)
        };
        let (draft, is_kept) = draft;
        let left = self.left_for_draft(&draft).await;
        let lost = found::Lost {
            draft: &draft,
            left: &left,
            has_form: seen.is_some(),
        };
        if let Some(question) = lost.question(known, texts) {
            let yes = StoryRequest::Drop {
                id,
                seen: seen.map(<[Uuid]>::to_vec),
                known: Some(found::known_draft(&draft)),
                texts: left.lost(),
            };
            let yes = Box::new(yes);
            return Ok(Some(StoryAnswer::WouldLose { question, yes }));
        }
        let draft = is_kept.then_some(draft);
        let Some(aside) = self.set_aside(left.all()).await? else {
            return Ok(None);
        };
        let removed = self.remove_draft(id, draft, &[]).await;
        self.end_aside(aside, removed == Ok(true)).await;
        if removed? {
            return Ok(Some(StoryAnswer::Done(String::new())));
        }
        Err(CHANGED_ELSEWHERE.into())
    }

    /// Returns whether it is gone. If somebody else changed it, that one stays.
    /// `draft` is what the disk has, and `texts` are files of the editor that nobody
    /// needs without it. The caller has its turn.
    async fn remove_draft(
        &self,
        id: Uuid,
        draft: Option<Draft>,
        texts: &[KnownText],
    ) -> Result<bool, String> {
        let mut kept = None;
        if let Some((draft, desk)) = draft.zip(self.desk()) {
            let (store, account) = (desk.store.clone(), draft.account.clone());
            let removed = on_disk(move || store.remove(&draft)).await;
            if removed.is_err() {
                // A disk that hangs can still do it later.
                self.change(|state| {
                    if let Some(entry) = state.new_stories.find(id, account.as_ref()) {
                        entry.draft = entry.draft.maybe_removed();
                    }
                });
            }
            if let Removal::Kept { kept: ours, other } =
                removed?.map_err(|error| error.to_string())?
            {
                kept = ours.or(other);
            }
        }
        let is_gone = kept.is_none();
        self.change(|state| {
            state.new_stories.remove(id);
            state.take_draft(kept.map(|draft| *draft));
        });
        if is_gone {
            self.remove_texts(texts).await;
        }
        Ok(is_gone)
    }

    async fn template(
        &self,
        form: &StoryForm,
    ) -> Result<(crate::story_draft::Template, Vec<String>), String> {
        let desk = self.desk().ok_or(NO_DRAFTS)?;
        desk.template(&form.project, &form.kind, form.text.clone())
            .await
    }

    async fn form(
        &self,
        account: &Account,
        project: Option<&str>,
        kind: Option<&str>,
    ) -> Result<StoryForm, PortError> {
        let (project, kind) = (project.map(String::from), kind.map(String::from));
        self.ask_jira(account, async move |jira| {
            jira.form(project.as_deref(), kind.as_deref()).await
        })
        .await
    }

    /// Calls Jira with the login of this account, or not at all.
    pub(super) async fn ask_jira<T, F>(
        &self,
        account: &Account,
        call: impl FnOnce(Arc<dyn Jira>) -> F,
    ) -> Result<T, PortError>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, PortError>> + Send + 'static,
    {
        let turns = self.sources().turns(Feed::Jira);
        let (jira, login) = {
            let mut state = self.lock();
            let jira = self.jira_now(&mut state);
            if state.whose.account != *account {
                return Err(PortError::NotSent(ACCOUNT_CHANGED.into()));
            }
            if state.stop.is_on {
                return Err(PortError::NotSent(STOPPING.into()));
            }
            (jira, *self.logins().borrow())
        };
        if let Some(why) = turns.closed() {
            return Err(why);
        }
        let answer = tokio::select! {
            biased;
            () = self.until_other_login(login) => Err(PortError::NoAnswer(LOGIN_CHANGED.into())),
            () = self.wait_for_stop() => Err(PortError::NoAnswer(STOPPING.into())),
            answer = fetch(CALL_LIMIT, "Jira", call(jira)) => answer,
        };
        self.lock().heard(&answer);
        if let Err(why) = &answer
            && why.closes_service()
            && self.take_jira(login, Err(why.clone()))
        {
            turns.close(why.clone());
        }
        answer
    }
}

/// Remembers how Jira calls the fields, for those that another work type lacks.
fn naming_fields(draft: &Draft, form: &StoryForm) -> Draft {
    let new = form.fields.iter().map(|x| (x.id.clone(), x.name.clone()));
    let mut draft = draft.clone();
    draft.names.extend(new);
    draft
}

fn page(draft: &Draft, form: StoryForm, notes: Vec<String>) -> StoryAnswer {
    page_with(draft, form, notes, None)
}

fn page_with(
    draft: &Draft,
    form: StoryForm,
    notes: Vec<String>,
    found: Option<FoundText>,
) -> StoryAnswer {
    StoryAnswer::Page(Box::new(StoryPage {
        id: draft.id,
        version: draft.version,
        form,
        input: input(draft),
        notes,
        found,
        edit: None,
    }))
}

/// Enough to go on writing.
fn form_without_jira(draft: &Draft) -> StoryForm {
    StoryForm {
        project: draft.project.clone(),
        kinds: vec![draft.kind.clone()],
        kind: draft.kind.clone(),
        fields: Vec::new(),
        cannot: Vec::new(),
        text: None,
        has_estimate: draft.estimate.is_some(),
    }
}
