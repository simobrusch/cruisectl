//! Notes become drafts before anything else happens: before Jira or a program is
//! asked, and before the user is. Whatever goes wrong then, no word is lost.

use jiff::Timestamp;
use tokio::sync::OwnedMutexGuard;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::outcome::Outcome;
use super::verdict::Reason;
use super::{Account, Engine, GONE, STOPPED};
use crate::domain::{AiNote, FormKind, LONGEST_NOTE, MOST_AI_STORIES, StoryForm, in_line};
use crate::engine::create::desk::{AiRun, Entry};
use crate::engine::create::naming_fields;
use crate::engine::state::State;
use crate::engine::text::{STOPPING, one_line};
use crate::story_draft::{Draft, DraftStage, EPIC, Template};

/// The most characters of the note in the title of a draft.
const NOTE_IN_TITLE: usize = 80;
/// Why a draft has only the note while the user is asked.
const WAITS: &str = "You haven't agreed yet that an AI program gets this note.";
const IS_STORY: &str = "This note is a story already.";
const USED_AGAIN: &str = "This note was used again meanwhile.";
const CHANGED: &str = "Somebody has changed this draft, so no AI writes over it.";

/// Why no AI writes a story from a note.
pub(super) struct Untaken {
    pub outcome: Outcome,
    /// Whether the note is nowhere but in the window.
    pub is_lost: bool,
}

impl Untaken {
    fn lost(outcome: Outcome) -> Self {
        Self {
            outcome,
            is_lost: true,
        }
    }
}

/// A note that is on disk, for as long as an AI may write it.
pub(super) struct Writing {
    pub id: Uuid,
    pub note: String,
    pub has_epic: bool,
    pub cancel: CancellationToken,
    /// Nobody else changes or sends the draft meanwhile.
    _turn: OwnedMutexGuard<()>,
}

impl Engine {
    /// `is_answer` if the user has just agreed: the draft is there then, or it was
    /// thrown away.
    pub(super) async fn take_note(
        &self,
        account: &Account,
        note: &AiNote,
        is_answer: bool,
    ) -> Result<Writing, Untaken> {
        let cancel = CancellationToken::new();
        let run = AiRun {
            cancel: cancel.clone(),
            stopped: None,
        };
        let now = self.desk().map(|desk| desk.store.now());
        let mut begun = Err(Untaken::lost(Outcome::Nothing(GONE.into())));
        self.change(|state| begun = state.begin_note(account, note, run, is_answer, now));
        let writing = Writing {
            id: note.id,
            note: note.text.trim().into(),
            has_epic: note.epic.is_some(),
            cancel,
            _turn: begun?,
        };
        let id = writing.id;
        if let Err((_, why)) = self.save_draft(account, id, Draft::clone).await {
            // The window still shows the note.
            self.forget_run(account, id, &why);
            return Err(Untaken::lost(Outcome::Waits(why)));
        }
        let older = self.older_tries(account, id, false).await;
        self.drop_tries(older).await;
        Ok(writing)
    }

    /// Now it's known what a story needs.
    pub(super) async fn place_note(
        &self,
        account: &Account,
        id: Uuid,
        form: &StoryForm,
        template: &Template,
    ) -> Result<(), String> {
        let place = |draft: &Draft| {
            let draft = if draft.is_unplaced() {
                with_epic_of(draft, form).placed(&form.project, &form.kind, template)
            } else {
                draft.clone()
            };
            naming_fields(&draft, form)
        };
        let placed = self.save_draft(account, id, place).await;
        let (draft, _) = placed.map_err(|(_, why)| why)?;
        let older = self.older_tries(account, id, false).await;
        self.drop_tries(older).await;
        let is_here = draft.project == form.project && draft.kind == form.kind;
        is_here.then_some(()).ok_or_else(|| {
            format!(
                "This note is for {}, and new stories go to {} now.",
                draft.project, form.project
            )
        })
    }

    /// No AI writes this one. Returns why: the user may have stopped it before
    /// `why` came up.
    pub(super) async fn leave_note(
        &self,
        account: &Account,
        writing: Writing,
        why: &str,
    ) -> String {
        let why = self.forget_run(account, writing.id, why);
        let saved = self.save_draft(account, writing.id, Draft::clone).await;
        if saved.is_err() {
            tracing::warn!("could not save why no AI writes a story");
        }
        why
    }

    /// The same for all that wait for the user's answer.
    pub(super) async fn ask_first(&self, account: &Account, writings: Vec<Writing>) {
        for writing in writings {
            self.leave_note(account, writing, WAITS).await;
        }
    }

    /// The same for a reason that all of them share.
    pub(super) async fn leave_notes(
        &self,
        account: &Account,
        writings: Vec<Writing>,
        why: &str,
    ) -> Vec<Outcome> {
        let mut outcomes = Vec::new();
        for writing in writings {
            let id = writing.id;
            let why = self.leave_note(account, writing, why).await;
            self.log_left(account, id, &Reason::new("no AI was asked", ""));
            outcomes.push(Outcome::Waits(why));
        }
        outcomes
    }

    fn forget_run(&self, account: &Account, id: Uuid, why: &str) -> String {
        let mut reason = why.to_string();
        self.change(|state| {
            if let Some(entry) = state.new_stories.find(id, account.as_ref()) {
                let stopped = entry.ai.take().and_then(|run| run.stopped);
                reason = stopped.map_or_else(|| why.to_string(), String::from);
                entry.draft = entry.draft.left_by_ai(Some(reason.clone()));
            }
        });
        reason
    }
}

impl State {
    /// Another window may have used the same note since, and then it's there.
    fn gone_note(&self, account: &Account, id: Uuid, now: Option<Timestamp>) -> Untaken {
        let mut replaced = self.new_stories.replaced.iter();
        let replaced = replaced.find(|draft| draft.id == id && draft.account == *account);
        let other = replaced.and_then(|draft| self.made_from_note(draft, now, &[]));
        match other {
            Some(other) => Untaken {
                outcome: Outcome::Nothing(format!("{USED_AGAIN} {}", in_line(&other))),
                is_lost: false,
            },
            None => Untaken::lost(Outcome::Nothing(GONE.into())),
        }
    }

    /// The draft of the note belongs to an AI from now on, and its card says so.
    fn begin_note(
        &mut self,
        account: &Account,
        note: &AiNote,
        run: AiRun,
        is_answer: bool,
        now: Option<Timestamp>,
    ) -> Result<OwnedMutexGuard<()>, Untaken> {
        if self.new_stories.is_closing || self.stop.is_on {
            return Err(Untaken::lost(Outcome::Nothing(STOPPING.into())));
        }
        let mut finished = self.new_stories.finished.iter();
        if finished.any(|one| one.id == note.id) {
            return Err(Untaken {
                outcome: Outcome::Nothing(IS_STORY.into()),
                is_lost: false,
            });
        }
        if self.new_stories.find(note.id, account.as_ref()).is_none() {
            let mut open = self.new_stories.open.iter();
            if is_answer || open.any(|entry| entry.draft.id == note.id) {
                return Err(self.gone_note(account, note.id, now));
            }
            let draft = Draft::of_note(note, &title_of(&note.text), account.as_ref());
            let draft = draft.left_by_ai(Some(WAITS.into()));
            self.new_stories.open.push(Entry::new(draft, None));
        }
        let entry = self.new_stories.find(note.id, account.as_ref());
        let entry = entry.ok_or_else(|| Untaken::lost(Outcome::Nothing(GONE.into())))?;
        let draft = &entry.draft;
        // It may be left from a try that couldn't save it.
        let is_lost = !draft.is_on_disk();
        let waits = |why: &str| Untaken {
            outcome: Outcome::Waits(why.into()),
            is_lost,
        };
        let has_note = draft.is_only_a_note() && draft.note() == Some(note.text.trim());
        if entry.ai.is_some() || entry.is_sending || draft.stage != DraftStage::Writing || !has_note
        {
            return Err(waits(CHANGED));
        }
        // Another one was stopped while the question was open.
        let reason = draft.ai_reason().filter(|why| is_answer && *why != WAITS);
        if let Some(why) = reason {
            return Err(waits(why));
        }
        let turn = entry.turn.clone().try_lock_owned();
        let turn = turn.map_err(|_| waits(CHANGED))?;
        entry.ai = Some(run);
        entry.is_kept = true;
        entry.draft = draft.written_by(None);
        Ok(turn)
    }
}

/// Does this work, unless the user stops all of the stories meanwhile. Only for
/// work that can be left at any point.
pub(super) async fn until_stopped<T>(
    writings: &[Writing],
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let all_stopped = async {
        for writing in writings {
            writing.cancel.cancelled().await;
        }
    };
    tokio::select! {
        biased;
        () = all_stopped => Err(STOPPED.into()),
        done = work => done,
    }
}

/// The start of the note.
pub(super) fn title_of(note: &str) -> String {
    let first = note.lines().find(|line| !line.trim().is_empty());
    let first = one_line(first.unwrap_or_default());
    first.chars().take(NOTE_IN_TITLE).collect()
}

/// The epic of the note in the field that Jira has for it.
fn with_epic_of(draft: &Draft, form: &StoryForm) -> Draft {
    let mut fields = form.fields.iter();
    let field = fields.find(|field| field.kind == FormKind::Parent);
    let mut draft = draft.clone();
    if let Some(field) = field.filter(|field| field.id != EPIC)
        && let Some(epic) = draft.fields.remove(EPIC)
    {
        draft.fields.insert(field.id.clone(), epic);
    }
    draft
}

pub(super) fn check(notes: &[AiNote]) -> Result<(), String> {
    if notes.is_empty() || notes.iter().any(|note| note.text.trim().is_empty()) {
        return Err("Say in a few words what the story is about, such as :ai pay by card.".into());
    }
    if notes.len() > MOST_AI_STORIES {
        return Err(format!(
            "An AI writes at most {MOST_AI_STORIES} stories at once."
        ));
    }
    if notes
        .iter()
        .any(|note| note.text.chars().count() > LONGEST_NOTE)
    {
        return Err(format!(
            "The note is too long: {LONGEST_NOTE} characters are enough."
        ));
    }
    Ok(())
}
