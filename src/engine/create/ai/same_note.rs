//! What else was made from a note, so that it never makes two stories without a
//! yes.

use jiff::Timestamp;
use uuid::Uuid;

use crate::domain::quoted;
use crate::engine::create::desk::Entry;
use crate::engine::state::State;
use crate::engine::text::one_line;
use crate::story_draft::{Draft, DraftStage};

const UNREAD: &str =
    "cruisectl can't read which drafts became stories, so this note may be one already.";

impl State {
    /// What the user has to know before a story is made from the note of this draft.
    /// A draft counts for as long as it exists, except for those in `without`.
    pub(in crate::engine::create) fn same_note(
        &self,
        draft: &Draft,
        now: Option<Timestamp>,
        without: &[Uuid],
    ) -> Option<String> {
        draft.note()?;
        let unread = || self.new_stories.is_unread.then(|| UNREAD.into());
        self.made_from_note(draft, now, without).or_else(unread)
    }

    /// The story or the draft that came from the same note.
    pub(super) fn made_from_note(
        &self,
        draft: &Draft,
        now: Option<Timestamp>,
        without: &[Uuid],
    ) -> Option<String> {
        let open = self.new_stories.open.iter().filter(|entry| {
            let id = entry.draft.id;
            id != draft.id && !without.contains(&id) && entry.draft.may_share_note_with(draft)
        });
        let beside = || {
            // A story that Jira may have is more important than a draft.
            let one = open.min_by_key(|entry| !may_be_in_jira(entry))?;
            Some(says(one))
        };
        self.story_of_note(draft, now).or_else(beside)
    }

    /// The story that an AI made from this note not long ago.
    fn story_of_note(&self, draft: &Draft, now: Option<Timestamp>) -> Option<String> {
        let now = now?;
        let mut finished = self.new_stories.finished.iter().rev();
        let one = finished.find(|one| one.is_from_note_of(draft, now))?;
        let mut stories = self.board.stories.iter();
        let story = stories.find(|story| story.key == one.key);
        let title = story.map(|story| format!("\n{}", quoted(&one_line(&story.title))));
        let title = title.unwrap_or_default();
        Some(format!("{} was made from the same note.{title}", one.key))
    }

    /// Those that an AI writes, but began later than this one. If two counted for
    /// each other, there would be no story at all.
    pub(super) fn written_after(&self, id: Uuid) -> Vec<Uuid> {
        let open = self.new_stories.open.iter();
        let later = open.skip_while(|entry| entry.draft.id != id).skip(1);
        let written = later.filter(|entry| entry.ai.is_some());
        written.map(|entry| entry.draft.id).collect()
    }
}

fn may_be_in_jira(entry: &Entry) -> bool {
    let is_sent = matches!(entry.draft.stage, DraftStage::Sent | DraftStage::Missing);
    entry.is_sending || is_sent
}

fn says(entry: &Entry) -> String {
    let title = quoted(&one_line(entry.draft.title.trim()));
    if entry.is_sending {
        return format!(
            "Another story from the same note is being sent to Jira, see :backlog.\n{title}"
        );
    }
    if may_be_in_jira(entry) {
        return format!(
            "Another story from the same note may already be in Jira, see :backlog.\n{title}"
        );
    }
    if entry.ai.is_some() {
        return "An AI is writing a story from the same note, see :backlog.".into();
    }
    format!("Another draft was made from the same note.\n{title}")
}
