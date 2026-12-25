//! What stays on this computer: answers to remarks, links, and the notes of a
//! review that isn't sent yet.

use jiff::Timestamp;
use tokio::time::timeout;

use super::unchanged;
use crate::domain::{Answered, Deed, OwnAnswer, PrId, ReviewDraft};
use crate::engine::Engine;
use crate::engine::action_log::NOTE_LIMIT;
use crate::engine::disk::Disk;
use crate::engine::linking::keep_link;
use crate::engine::state::State;
use crate::engine::text::STOPPING;
use crate::engine::trouble::Source;
use crate::protocol::{ActionOutcome, DraftRequest};
use crate::store::Store;

const OF_PERSON: &str = "Nothing was changed. A person wrote this. Answer it, or \
    mark it as seen.";
const NO_REASON: &str = "Nothing was changed. Say why you reject this, or nobody can tell later.";
const NOT_SAVED: &str = "Your answer counts for now, but it isn't saved yet. If the engine stops \
    before that, it is lost.";
const LINK_NOT_SAVED: &str = "This counts for now, but it isn't saved yet. If the engine stops \
    before that, it is lost.";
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
                state.keep_answer(pr, remark, None);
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
                DraftRequest::Keep(draft) => {
                    let pr = draft.pr.clone();
                    state.change_review(&pr, Some(*draft));
                    pr
                }
                DraftRequest::Drop(pr) => {
                    state.change_review(&pr, None);
                    pr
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
    pub fn load_reviews(&mut self) {
        self.reviews.drafts = self.loaded(Source::SavedReviews, self.store.drafts());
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

    /// Its notes are on GitHub now. Those of another review stay: the user may have
    /// approved from elsewhere, or have written more since.
    pub fn review_was_sent(&mut self, deed: &Deed) {
        let Deed::Review {
            pr, body, lines, ..
        } = deed
        else {
            return;
        };
        let draft = self.reviews.of(pr);
        // The text of the review is only in the draft if a window has kept it there.
        let is_sent = |draft: &ReviewDraft| {
            let has_text = draft.body.is_empty() || draft.body == *body;
            has_text && draft.lost.is_empty() && draft.lines == *lines
        };
        if draft.is_some_and(is_sent) {
            self.change_review(pr, None);
        }
    }
}

async fn is_saved(disk: &Disk, source: Source) -> bool {
    // What the disk still lacks then says enough.
    let _ = timeout(NOTE_LIMIT, disk.until_idle()).await;
    !disk.lacks(source)
}
