//! What cruisectl has written into the pull request of a work, kept so that nothing is
//! written twice and nothing of a person is written over.
//!
//! The text is saved before it is sent. So after a crash, only exactly this text is looked
//! for, and one that was never saved was never sent.

use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::time::timeout;
use uuid::Uuid;

use super::deeds::{Answered, Asked, ask, github_failed, me};
use super::outside::Failure;
use super::shelf::Hub;
use super::words::unread;
use crate::domain::PartHash;
use crate::domain::pr_text::{own_part, part_hash};
use crate::domain::work::{Step, StepRecord, Work};
use crate::ports::{Found, LoopDeed, Sent};
use crate::store::{Loaded, Note, NoteKind, SavedWork, StepPart};

/// There is only one for each work.
const ID: &str = "pr-text";
const VERSION: u32 = 1;
/// How long a text waits for the time of GitHub. Without it, one whose answer gets lost can
/// be harder to find.
const TIME_LIMIT: Duration = Duration::from_secs(10);
/// How far the clock of this computer may be ahead of the one of GitHub.
const CLOCKS: SignedDuration = SignedDuration::from_mins(5);

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Kept {
    /// Our part of the description as GitHub has it, or `None` if it has none of ours.
    /// `draft` may have changed that.
    part: PartHash,
    /// What was sent, or is about to be, if nobody knows yet whether it arrived.
    draft: Option<Draft>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Draft {
    /// The step that it is for.
    step: Uuid,
    /// By the clock of GitHub, right before it was sent. `None` if nobody knew it.
    since: Option<Timestamp>,
    text: Text,
    /// It surely never reached GitHub. The step still looks there first, so that it waits
    /// until GitHub can be reached.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_unsent: bool,
}

#[derive(Clone, Serialize, Deserialize)]
enum Text {
    Open {
        base: String,
        title: String,
        body: String,
    },
    Describe {
        part: String,
        was: PartHash,
    },
}

impl Text {
    fn of(deed: &LoopDeed) -> Option<Self> {
        match deed.clone() {
            LoopDeed::Open {
                base, title, body, ..
            } => Some(Self::Open { base, title, body }),
            LoopDeed::Describe { part, was, .. } => Some(Self::Describe { part, was }),
            _ => None,
        }
    }

    fn deed(&self, work: &Work) -> Option<LoopDeed> {
        match self.clone() {
            Self::Open { base, title, body } => Some(LoopDeed::Open {
                repo: work.repo.clone(),
                branch: work.branch.clone(),
                base,
                title,
                body,
            }),
            Self::Describe { part, was } => {
                let pr = work.pr.clone()?;
                Some(LoopDeed::Describe { pr, part, was })
            }
        }
    }

    /// Our part of the description if this has arrived.
    fn part(&self) -> Option<&str> {
        match self {
            Self::Open { body, .. } => own_part(body).ok(),
            Self::Describe { part, .. } => Some(part),
        }
    }

    fn hash(&self) -> PartHash {
        self.part().map_or(PartHash(None), part_hash)
    }
}

impl Kept {
    /// If it can't be read, it is as if we had written nothing. Then our own part looks like
    /// one of somebody else, and stays as it is.
    fn of(notes: &Loaded<Note>) -> Self {
        let mut notes = notes.items.iter();
        let note = notes.find(|note| note.id == ID && note.version == VERSION);
        let kept = note.and_then(|note| serde_json::from_value(note.json.clone()).ok());
        kept.unwrap_or_default()
    }

    async fn read(hub: &Hub, saved: &SavedWork) -> Result<Self, Failure> {
        let notes = hub.outside.book.notes(NoteKind::Proof, saved.work.id).await;
        notes
            .map(|notes| Self::of(&notes))
            .map_err(|error| unread(&error))
    }

    fn note(&self) -> Note {
        Note {
            id: ID.into(),
            version: VERSION,
            json: json!(self),
        }
    }

    fn draft_for(&self, record: &StepRecord) -> Option<&Draft> {
        let draft = self.draft.as_ref();
        draft.filter(|draft| draft.step == record.id)
    }

    /// What to keep once this answer has come, or `None` if nobody knows more than before.
    pub fn after(&self, answer: &Answered) -> Option<Note> {
        let part = match answer {
            Answered::Unclear => return None,
            Answered::NotSent => {
                let mut kept = self.clone();
                kept.draft.as_mut()?.is_unsent = true;
                return Some(kept.note());
            }
            Answered::Done(_) => self.draft.as_ref()?.text.hash(),
            // It surely changed nothing.
            Answered::Failed(_) | Answered::Theirs(_) => self.part.clone(),
        };
        let kept = Self { part, draft: None };
        Some(kept.note())
    }
}

/// The deed for a step that writes a text, once that is saved.
pub(super) async fn prepare(
    hub: &Hub,
    saved: &SavedWork,
    record: &StepRecord,
) -> Result<(Asked, Kept), Failure> {
    let kept = Kept::read(hub, saved).await?;
    let mut asked = ask(hub, saved, record).await?;
    let part = known_part(hub, saved, &kept).await?;
    if let LoopDeed::Describe { was, .. } = &mut asked.deed {
        was.clone_from(&part);
    }
    let since = timeout(TIME_LIMIT, hub.outside.hands.now()).await;
    let draft = Text::of(&asked.deed).map(|text| Draft {
        step: record.id,
        since: since.ok().flatten(),
        text,
        is_unsent: false,
    });
    let kept = Kept { part, draft };
    let book = &hub.outside.book;
    let saving = book.keep(saved.work.id, NoteKind::Proof, kept.note());
    saving.await.map_err(|error| unread(&error))?;
    Ok((asked, kept))
}

/// Our part as GitHub has it by now. If the last text was sent without an answer, only a
/// look can tell.
async fn known_part(hub: &Hub, saved: &SavedWork, kept: &Kept) -> Result<PartHash, Failure> {
    let (Some(draft), Some(pr)) = (&kept.draft, &saved.work.pr) else {
        return Ok(kept.part.clone());
    };
    let Some(part) = draft.text.part().filter(|_| !draft.is_unsent) else {
        return Ok(kept.part.clone());
    };
    let deed = LoopDeed::Describe {
        pr: pr.clone(),
        part: part.into(),
        was: kept.part.clone(),
    };
    let since = match draft.text {
        // Without its time, a text for an open one could be any of its versions. But an
        // opening is no version: as soon as there are two, somebody has changed what we opened.
        Text::Open { .. } => draft.since.or(Some(Timestamp::UNIX_EPOCH)),
        // If our part from before is there, it is ours. With the time, any two changes of the
        // description would look as if somebody had put it back.
        Text::Describe { .. } if kept.part.0.is_some() => None,
        Text::Describe { .. } => draft.since,
    };
    let sent = Sent {
        since,
        earlier: saved.beside.earlier.clone(),
        ..Sent::default()
    };
    let found = hub.outside.hands.find_out(&me(saved)?, &deed, &sent).await;
    Ok(match found.map_err(|error| github_failed(&error))? {
        Found::NotMade(_) => kept.part.clone(),
        // If a person changed it, it is another one than ours, and is left alone.
        Found::Made(_) | Found::Unclear => draft.text.hash(),
    })
}

/// A text whose step has ended without an answer.
pub(super) struct Sought {
    pub asked: Asked,
    /// When it was sent, by the clock of GitHub.
    pub since: Option<Timestamp>,
    /// It surely never reached GitHub.
    pub is_unsent: bool,
}

/// What to look for after a step that writes a text. `None` if there never was one.
pub(super) async fn sought(
    hub: &Hub,
    saved: &SavedWork,
    record: &StepRecord,
) -> Result<Option<Sought>, Failure> {
    let kept = Kept::read(hub, saved).await?;
    if let Some(draft) = kept.draft_for(record)
        && let Some(deed) = draft.text.deed(&saved.work)
    {
        let me = me(saved)?;
        return Ok(Some(Sought {
            asked: Asked { me, deed },
            since: draft.since,
            is_unsent: draft.is_unsent,
        }));
    }
    if record.step != Step::Open {
        return Ok(None);
    }
    // The user can have opened one, or an engine that is gone.
    let since = began(hub, saved).await?;
    Ok(Some(Sought {
        asked: ask(hub, saved, record).await?,
        since,
        is_unsent: false,
    }))
}

/// A pull request that was closed before this belongs to something else.
async fn began(hub: &Hub, saved: &SavedWork) -> Result<Option<Timestamp>, Failure> {
    let steps = hub.outside.book.steps(saved.work.id).await;
    let steps = steps.map_err(|error| unread(&error))?.items;
    let began = steps.iter().filter_map(|line| match &line.part {
        StepPart::Began(record) => Some(record.began),
        StepPart::Ended { .. } => None,
    });
    let began = began.min();
    Ok(began.and_then(|began| began.checked_sub(CLOCKS).ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::work::Yield;

    fn draft(text: &str) -> Draft {
        Draft {
            step: Uuid::nil(),
            since: None,
            text: Text::Describe {
                part: text.into(),
                was: PartHash(None),
            },
            is_unsent: false,
        }
    }

    /// As it is read again after this answer.
    fn after(kept: &Kept, answer: &Answered) -> Option<Kept> {
        let notes = Loaded {
            items: vec![kept.after(answer)?],
            problems: Vec::new(),
        };
        Some(Kept::of(&notes))
    }

    /// Without the text, the step would look for nothing, and use up its tries while the
    /// computer is offline.
    #[test]
    fn a_text_that_was_not_sent_stays_and_says_so() {
        let before = part_hash("before");
        let kept = Kept {
            part: before.clone(),
            draft: Some(draft("now")),
        };

        let after = after(&kept, &Answered::NotSent).expect("a note");

        assert_eq!(after.part, before);
        let draft = after.draft.expect("the text");
        assert!(draft.is_unsent);
        assert_eq!(draft.text.part(), Some("now"));
    }

    /// Or the next text would replace the one of a person, or never replace ours.
    #[test]
    fn a_part_is_ours_only_once_it_has_arrived() {
        let before = part_hash("before");
        let kept = Kept {
            part: before.clone(),
            draft: Some(draft("now")),
        };
        let after = |answer| {
            let kept = after(&kept, &answer)?;
            assert!(kept.draft.is_none());
            Some(kept.part)
        };
        assert_eq!(
            after(Answered::Done(Yield::Nothing)),
            Some(part_hash("now"))
        );
        assert_eq!(after(Answered::Theirs(String::new())), Some(before.clone()));
        let failure = Failure {
            why: String::new(),
            again: true,
        };
        assert_eq!(after(Answered::Failed(failure)), Some(before));
        assert_eq!(after(Answered::Unclear), None);
    }

    /// Then whatever is in the description looks like the words of somebody else.
    #[test]
    fn without_a_readable_note_nothing_is_ours() {
        let kept = Kept {
            part: part_hash("before"),
            draft: Some(draft("now")),
        };
        for note in [
            Note {
                version: VERSION + 1,
                ..kept.note()
            },
            Note {
                json: json!("?"),
                ..kept.note()
            },
        ] {
            let notes = Loaded {
                items: vec![note],
                problems: Vec::new(),
            };
            let read = Kept::of(&notes);
            assert_eq!(read.part, PartHash(None));
            assert!(read.draft.is_none());
        }
    }
}
