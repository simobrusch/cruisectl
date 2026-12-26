//! What stays on this computer: answers to remarks, links, and the notes of a
//! review that isn't sent yet.

use jiff::Timestamp;
use tokio::time::timeout;
use uuid::Uuid;

use super::unchanged;
use crate::domain::{
    Answered, Deed, DeedId, Errand, LineRemark, OwnAnswer, PrId, ReviewDraft, Sha,
};
use crate::engine::Engine;
use crate::engine::action_log::NOTE_LIMIT;
use crate::engine::disk::Disk;
use crate::engine::linking::keep_link;
use crate::engine::state::State;
use crate::engine::text::STOPPING;
use crate::engine::trouble::Source;
use crate::protocol::{ActionOutcome, DraftRequest};
use crate::store::{DeedState, Store};

const OF_PERSON: &str = "Nothing was changed. A person wrote this. Answer it, or \
    mark it as seen.";
const NO_REASON: &str = "Nothing was changed. Say why you reject this, or nobody can tell later.";
const NOT_SAVED: &str = "Your answer counts for now, but it isn't saved yet. If the engine stops \
    before that, it is lost.";
const LINK_NOT_SAVED: &str = "This counts for now, but it isn't saved yet. If the engine stops \
    before that, it is lost.";
const OTHER_COMMIT: &str = "Your other notes are about another commit by now. Close this and open \
    it again.";
const OTHER_TEXT: &str = "Another window has changed this note. Close this and open it again.";
const SENT: &str = "This note went out with your review. Change or delete it on GitHub.";
const OTHER_NOTES: &str = "Your notes have changed since. Close this and open it again.";
const NOTES_NOT_SAVED: &str = "Your notes are kept for now, but they aren't saved yet. If the \
    engine stops before that, they are lost.";

/// The answer to a [`DraftRequest`]: the notes as they are now.
type Notes = Result<Option<Box<ReviewDraft>>, String>;

/// Reviews that the user has not sent yet.
#[derive(Default)]
pub struct Reviews {
    drafts: Vec<ReviewDraft>,
    /// What the disk may lack, `None` for those that have to go.
    unsaved: Vec<(PrId, Option<ReviewDraft>)>,
}

impl Reviews {
    pub fn all(&self) -> &[ReviewDraft] {
        &self.drafts
    }

    fn of(&self, pr: &PrId) -> Option<&ReviewDraft> {
        self.drafts.iter().find(|draft| draft.pr == *pr)
    }
}

impl Engine {
    pub(super) async fn do_here(&self, me: Option<&str>, deed: Deed) -> ActionOutcome {
        let (source, not_saved) = match deed {
            Deed::Answer { .. } | Deed::ForgetAnswer { .. } => (Source::SavedAnswers, NOT_SAVED),
            _ => (Source::SavedLinks, LINK_NOT_SAVED),
        };
        let disk = match self.keep_here(me, deed) {
            Ok(disk) => disk,
            Err(why) => return ActionOutcome::Failed(why),
        };
        if is_saved(&disk, source).await {
            ActionOutcome::Done(String::new())
        } else {
            ActionOutcome::Failed(not_saved.into())
        }
    }

    /// Returns the disk that saves it now.
    fn keep_here(&self, me: Option<&str>, deed: Deed) -> Result<Disk, String> {
        let mut state = self.lock();
        state.may_act(me).map_err(|why| match why {
            STOPPING => why.into(),
            why => unchanged(why),
        })?;
        let disk = match deed {
            Deed::Answer {
                pr,
                remark,
                answer,
                edited,
            } => {
                // It stays a matter between people. The user can only take it off
                // their own list.
                if answer != Answered::Seen && state.github.is_of_person(&pr, &remark) {
                    return Err(OF_PERSON.into());
                }
                if matches!(&answer, Answered::Rejected(why) if why.trim().is_empty()) {
                    return Err(NO_REASON.into());
                }
                let own = OwnAnswer {
                    answer,
                    at: Timestamp::now(),
                    edited,
                };
                state.keep_answer(pr, remark, Some(own));
                state.store.clone()
            }
            Deed::ForgetAnswer { pr, remark } => {
                for same in state.github.same_as(&pr, &remark) {
                    state.keep_answer(pr.clone(), same, None);
                }
                state.store.clone()
            }
            deed => keep_link(&mut state, &deed)?,
        };
        self.publish(&mut state);
        Ok(disk)
    }

    /// Reads or changes a text for GitHub that is only on this computer.
    pub async fn draft(&self, request: DraftRequest) -> Notes {
        let request = match request {
            DraftRequest::KeepText { text, me, deed } => {
                self.keep_for_later(&text, me, *deed).await;
                return Ok(None);
            }
            DraftRequest::DropText(text) => {
                self.throw_away(&text).await;
                return Ok(None);
            }
            request => request,
        };
        let (pr, disk) = {
            let mut state = self.lock();
            if state.stop.is_on {
                return Err(STOPPING.into());
            }
            let pr = match request {
                DraftRequest::Read(pr) => return Ok(state.reviews.of(&pr).cloned().map(Box::new)),
                DraftRequest::Note { pr, head, was, now } => {
                    let now = now.map(|now| *now);
                    state.change_note(&pr, &head, was.as_deref(), now)?;
                    pr
                }
                DraftRequest::Move { was, now } => {
                    state.move_notes(&was, *now);
                    was.pr
                }
                DraftRequest::KeepText { .. } | DraftRequest::DropText(_) => return Ok(None),
            };
            self.publish(&mut state);
            (pr, state.store.clone())
        };
        if !is_saved(&disk, Source::SavedReviews).await {
            return Err(NOTES_NOT_SAVED.into());
        }
        Ok(self.lock().reviews.of(&pr).cloned().map(Box::new))
    }
}

impl State {
    /// Also takes out what GitHub has, because the engine can have ended before that.
    pub fn load_reviews(&mut self) {
        self.reviews.drafts = self.loaded(Source::SavedReviews, self.store.drafts());
        let is_unnamed = |note: &LineRemark| note.id.is_nil();
        let old = self.reviews.drafts.iter();
        let old = old.filter(|draft| draft.lines.iter().chain(&draft.lost).any(is_unnamed));
        for mut draft in old.cloned().collect::<Vec<_>>() {
            let notes = draft.lines.iter_mut().chain(&mut draft.lost);
            for note in notes.filter(|note| note.id.is_nil()) {
                note.id = Uuid::new_v4();
            }
            self.change_review(&draft.pr.clone(), Some(draft));
        }
        let made = self.known.all().filter(|saved| !saved.notes.is_empty());
        let made = made.filter(|saved| saved.state == DeedState::Made);
        for id in made.map(|saved| saved.id.clone()).collect::<Vec<_>>() {
            self.notes_were_sent(&id);
        }
    }

    fn change_review(&mut self, pr: &PrId, draft: Option<ReviewDraft>) {
        self.reviews.drafts.retain(|known| known.pr != *pr);
        self.reviews.drafts.extend(draft.clone());
        self.reviews.unsaved.retain(|(known, _)| known != pr);
        self.reviews.unsaved.push((pr.clone(), draft));
        // A new save replaces one that still waits, so it needs all that is unsaved.
        let all = self.reviews.unsaved.clone();
        let save = move |store: &mut Store| {
            all.iter().try_for_each(|(pr, draft)| match draft {
                Some(draft) => store.save_draft(draft),
                None => store.delete_draft(pr),
            })
        };
        self.store
            .save(Source::SavedReviews, "the notes of your review", save);
    }

    pub fn reviews_are_saved(&mut self) {
        self.reviews.unsaved.clear();
    }

    fn change_note(
        &mut self,
        pr: &PrId,
        head: &Sha,
        was: Option<&LineRemark>,
        now: Option<LineRemark>,
    ) -> Result<(), &'static str> {
        let known = self.reviews.of(pr).cloned();
        let mut draft = known.unwrap_or_else(|| ReviewDraft {
            pr: pr.clone(),
            head: head.clone(),
            verdict: None,
            body: String::new(),
            lines: Vec::new(),
            lost: Vec::new(),
            at: Timestamp::now(),
        });
        if draft.head != *head {
            return Err(OTHER_COMMIT);
        }
        let place = was.and_then(|was| draft.lines.iter().position(|note| note.is_same(was)));
        let is_new = |now: &LineRemark| was.is_none_or(|was| was.body.trim() != now.body.trim());
        if let (None, Some(was)) = (place, was)
            && !now.as_ref().is_some_and(is_new)
        {
            // The window has nothing of its own to save, only what was there before.
            if draft.lines.iter().any(|note| note.id == was.id) {
                return Err(OTHER_TEXT);
            } else if self.known.has_sent(was) {
                return Err(SENT);
            }
        }
        match (place, now) {
            (Some(at), Some(now)) => {
                let id = draft.lines[at].id;
                let now = LineRemark { id, ..now };
                // The user has changed it back to what is on GitHub already.
                if self.known.has_sent(&now) {
                    draft.lines.remove(at);
                } else {
                    draft.lines[at] = now;
                }
            }
            (Some(at), None) => {
                draft.lines.remove(at);
            }
            // The old text was sent, or another window has changed it. The new one must not
            // get lost with it.
            (None, Some(now)) => {
                let is_it = |note: &LineRemark| note.is_at(&now) && note.body == now.body;
                if !draft.lines.iter().any(is_it) {
                    // It stays the same note, so that its old text is known if that went out.
                    let old = was.map(|was| was.id).filter(|id| !id.is_nil());
                    let mut all = draft.lines.iter().chain(&draft.lost);
                    let is_free = |id: &Uuid| !all.any(|note| note.id == *id);
                    let id = old.filter(is_free).unwrap_or_else(Uuid::new_v4);
                    let now = LineRemark { id, ..now };
                    if !self.known.has_sent(&now) {
                        draft.lines.push(now);
                    }
                }
            }
            (None, None) => {}
        }
        self.keep_review(draft);
        Ok(())
    }

    fn move_notes(&mut self, was: &ReviewDraft, now: ReviewDraft) {
        let is_same = |known: &ReviewDraft| {
            known.head == was.head && known.lines == was.lines && known.lost == was.lost
        };
        if self.reviews.of(&was.pr).is_some_and(is_same) {
            self.keep_review(now);
        }
    }

    /// Without anything in it, it goes.
    fn keep_review(&mut self, draft: ReviewDraft) {
        let is_empty = draft.lines.is_empty() && draft.lost.is_empty() && draft.body.is_empty();
        let pr = draft.pr.clone();
        let at = Timestamp::now();
        let draft = (!is_empty).then_some(ReviewDraft { at, ..draft });
        self.change_review(&pr, draft);
    }

    /// The words of these are in a text now that is on disk.
    pub fn drop_lost_notes(&mut self, pr: &PrId, notes: &[LineRemark]) {
        let Some(mut draft) = self.reviews.of(pr).cloned() else {
            return;
        };
        let before = draft.lost.len();
        let is_in_text = |note: &LineRemark| notes.iter().any(|its| its.is_same(note));
        draft.lost.retain(|note| !is_in_text(note));
        if draft.lost.len() < before {
            self.keep_review(draft);
        }
    }

    /// The notes that this review had are on GitHub now, wherever new commits have moved
    /// them here. What the user has written or changed since stays.
    pub fn notes_were_sent(&mut self, id: &DeedId) {
        let Some(saved) = self.known.get(id) else {
            return;
        };
        let (Deed::Review { pr, .. }, notes) = (&saved.deed, saved.notes.clone()) else {
            return;
        };
        let Some(mut draft) = self.reviews.of(pr).cloned() else {
            return;
        };
        let was_sent = |note: &LineRemark| !note.id.is_nil() && notes.contains(&note.as_sent());
        let count = |draft: &ReviewDraft| draft.lines.len() + draft.lost.len();
        let before = count(&draft);
        draft.lines.retain(|note| !was_sent(note));
        draft.lost.retain(|note| !was_sent(note));
        if count(&draft) < before {
            self.keep_review(draft);
        }
    }

    /// A review has the notes that the user saw in its window. They can be on GitHub by
    /// now, or changed.
    pub fn objection_to_notes(&self, errand: &Errand) -> Option<String> {
        let Deed::Review {
            pr, head, lines, ..
        } = &errand.deed
        else {
            return None;
        };
        let draft = self.reviews.of(pr);
        let here = draft.filter(|draft| draft.head == *head);
        let has = |note: &LineRemark| here.is_some_and(|draft| draft.lines.contains(note));
        // Those in a text that is kept have left the draft with that.
        let text = errand.text.as_ref();
        let mut lost = text.into_iter().flat_map(|text| &text.notes);
        let kept = self.texts.0.iter();
        let kept = kept.filter(|kept| text.is_some_and(|text| text.names(kept.id)));
        let of_text: Vec<_> = kept.flat_map(|kept| &kept.notes).collect();
        let is_lost = |note: &LineRemark| {
            let of_draft = draft.into_iter().flat_map(|draft| &draft.lost);
            let mut all = of_draft.chain(of_text.iter().copied());
            all.any(|its| its.is_same(note))
        };
        let is_as_seen = lines.iter().all(has) && lost.all(is_lost);
        (!is_as_seen).then(|| OTHER_NOTES.into())
    }
}

async fn is_saved(disk: &Disk, source: Source) -> bool {
    // What the disk still lacks then says enough.
    let _ = timeout(NOTE_LIMIT, disk.until_idle()).await;
    !disk.lacks(source)
}
