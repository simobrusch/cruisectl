//! Decides what a save writes, so that a story reaches Jira once and no window
//! overwrites what another one wrote.

use jiff::Timestamp;
use uuid::Uuid;

use super::draft::{Draft, Saved};
use super::stage::{DraftStage, Try, until};

/// Why a save made a second draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyReason {
    /// Another window changed the first one, which is at this stage now. If that
    /// is sent, it is perhaps a story already.
    Changed(DraftStage),
    /// Another window removed the first one, perhaps because it is a story.
    Removed,
    Unreadable,
}

/// What is on disk for a draft in this window.
pub(super) enum OnDisk {
    Nothing,
    Readable(Box<Draft>),
    Unreadable,
}

impl OnDisk {
    /// Whether this is what the window saved or loaded last.
    pub fn is_known_to(&self, draft: &Draft) -> bool {
        match self {
            Self::Nothing => draft.last.is_none(),
            Self::Readable(there) => there.last.is_some() && there.last == draft.last,
            Self::Unreadable => false,
        }
    }

    fn draft(&self) -> Option<&Draft> {
        match self {
            Self::Readable(there) => Some(there),
            _ => None,
        }
    }

    /// Why the draft of the window can't take its place.
    fn reason(&self) -> CopyReason {
        match self {
            Self::Nothing => CopyReason::Removed,
            Self::Readable(there) => CopyReason::Changed(there.stage.clone()),
            Self::Unreadable => CopyReason::Unreadable,
        }
    }

    /// Whether the text of this version is on disk or was typed over by the user
    /// in another window. If the file is damaged, nobody knows.
    pub fn has_text_of(&self, draft: &Draft) -> bool {
        match self {
            Self::Nothing => draft.is_unchanged(),
            Self::Readable(there) => draft.is_unchanged() || there.has_content_of(draft),
            Self::Unreadable => false,
        }
    }

    pub fn into_draft(self) -> Option<Box<Draft>> {
        match self {
            Self::Readable(there) => Some(there),
            _ => None,
        }
    }
}

/// `None` if another window has another version, and this one may not or need not
/// be kept as it is: it was to be sent, perhaps a second time, or nothing was
/// typed here since. A copy gets this ID.
pub(super) fn plan(
    draft: &Draft,
    on_disk: &OnDisk,
    copy_id: Uuid,
    now: Timestamp,
) -> Option<Saved> {
    if on_disk.is_known_to(draft) {
        return Some(next(draft, None, now));
    }
    if draft.is_to_be_sent() {
        return None;
    }
    match on_disk.draft() {
        Some(there) if there.has_content_of(draft) => Some(joined(draft, there, now)),
        _ if draft.is_unchanged() && !matches!(on_disk, OnDisk::Unreadable) => None,
        _ => Some(next(draft, Some((copy_id, on_disk.reason())), now)),
    }
}

/// Whether nobody knows yet if the last try made a story. Only an answer of Jira
/// or a search that was late enough ends that.
fn is_in_doubt(draft: &Draft, now: Timestamp) -> bool {
    let is_over = match draft.stage {
        DraftStage::Refused(_) => true,
        DraftStage::Missing => draft.may_be_missing(now),
        DraftStage::Writing | DraftStage::Sent => false,
    };
    draft.last_stage() == Some(&DraftStage::Sent) && !is_over
}

/// The next state of this draft, or of its copy.
fn next(draft: &Draft, copy: Option<(Uuid, CopyReason)>, now: Timestamp) -> Saved {
    let (id, copied) = copy.map_or((draft.id, None), |(id, reason)| (id, Some(reason)));
    let in_doubt = is_in_doubt(draft, now);
    let first_sent = draft.is_to_be_sent();
    // Two drafts may both become stories, and so may two tries. No story may be
    // taken for another, so each gets a mark of its own.
    let is_used = draft.tries.iter().any(|one| one.mark == draft.mark);
    let goes_on = matches!(draft.stage, DraftStage::Writing | DraftStage::Sent);
    let new_mark = !in_doubt && (copied.is_some() || is_used && goes_on);
    let mark = if new_mark { Uuid::new_v4() } else { draft.mark };
    let content = draft.content();
    let at = now;
    let new_try = first_sent.then_some(Try { mark, at, content });
    Saved {
        id,
        mark,
        revision: Uuid::new_v4(),
        stage: if in_doubt {
            DraftStage::Sent
        } else {
            draft.stage.clone()
        },
        tries: until(draft.tries.iter().cloned().chain(new_try).collect(), now),
        content,
        first_sent,
        copied,
    }
}

/// The draft on disk has the same content, so one is enough. It is newer, so what
/// it says about the tries counts, unless this window knows how the last one
/// ended.
fn joined(draft: &Draft, there: &Draft, now: Timestamp) -> Saved {
    let same_try = draft.mark == there.mark;
    let was_sent = draft.last_stage() == Some(&DraftStage::Sent);
    let in_doubt = is_in_doubt(draft, now);
    let is_news = same_try
        && was_sent
        && match there.stage {
            DraftStage::Sent => !in_doubt,
            // Only an old file can say so.
            DraftStage::Writing => in_doubt,
            _ => false,
        };
    let stage = match is_news {
        true if in_doubt => DraftStage::Sent,
        true => draft.stage.clone(),
        false => there.stage.clone(),
    };
    let is_new = |one: &&Try| there.tries.iter().all(|other| other.mark != one.mark);
    let more = draft.tries.iter().filter(is_new);
    Saved {
        id: there.id,
        mark: there.mark,
        revision: Uuid::new_v4(),
        stage,
        tries: until(more.chain(&there.tries).cloned().collect(), now),
        content: there.content(),
        first_sent: false,
        copied: None,
    }
}

/// This version as a new draft that was never sent.
pub(super) fn apart(draft: &Draft, id: Uuid) -> Draft {
    Draft {
        id,
        mark: Uuid::new_v4(),
        stage: DraftStage::Writing,
        tries: Vec::new(),
        ..draft.clone()
    }
}

/// The draft of a save that crashed, as one of its own beside the one on disk.
/// `None` if it adds nothing.
pub(super) fn as_copy(left: &Draft, on_disk: &OnDisk, id: Uuid) -> Option<Draft> {
    let there = on_disk.draft();
    if there.is_some_and(|there| there.has_content_of(left)) {
        return None;
    }
    // The request comes after the save, so this one was never sent.
    if let Some(there) = there.filter(|there| there.stage != DraftStage::Sent) {
        return Some(Draft {
            id,
            mark: Uuid::new_v4(),
            stage: DraftStage::Writing,
            tries: there.tries.clone(),
            ..left.clone()
        });
    }
    let is_sent = left.stage == DraftStage::Sent;
    Some(Draft {
        id,
        mark: if is_sent { left.mark } else { Uuid::new_v4() },
        ..left.clone()
    })
}
