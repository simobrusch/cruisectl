//! Shows the stories that aren't in Jira yet among the others.
//!
//! They become stories of the UI's snapshot, with keys that Jira can't have.
//! Nothing can be done with them but to open them.

use uuid::Uuid;

use crate::domain::{
    EditStage, IssueId, Readiness, Snapshot, Status, Story, StoryKey, Unsaved, UnsavedStage,
};

/// No key of Jira has a space.
const PREFIX: &str = "new ";
const NOT_SAVED: &str = "not saved";

/// The snapshot with a story for each unsaved one, behind all others.
pub fn among_others(snapshot: Snapshot) -> Snapshot {
    let first = snapshot.columns.first();
    let status = first.and_then(|column| column.statuses.first());
    let cards = snapshot.unsaved.iter().map(|story| card(story, status));
    let cards: Vec<Story> = cards.collect();
    let stories = snapshot.stories.into_iter().chain(cards).collect();
    Snapshot {
        stories,
        ..snapshot
    }
}

pub fn is_unsaved(key: &StoryKey) -> bool {
    key.0.starts_with(PREFIX)
}

/// The story behind such a key.
pub fn behind<'a>(key: &StoryKey, s: &'a Snapshot) -> Option<&'a Unsaved> {
    let id: Uuid = key.0.strip_prefix(PREFIX)?.parse().ok()?;
    s.unsaved.iter().find(|story| story.id == id)
}

pub fn is_saving(key: &StoryKey, s: &Snapshot) -> bool {
    behind(key, s).is_some_and(|story| story.stage == UnsavedStage::Saving)
}

/// What to show instead of the key.
pub fn key_text<'a>(key: &'a StoryKey, s: &'a Snapshot) -> &'a str {
    match behind(key, s).map(|story| &story.stage) {
        Some(UnsavedStage::Created(key)) => &key.0,
        _ if is_unsaved(key) => NOT_SAVED,
        _ => &key.0,
    }
}

/// What a filter looks at instead of the key.
pub fn filter_text(key: &StoryKey) -> &str {
    if is_unsaved(key) { NOT_SAVED } else { &key.0 }
}

/// What to say on a story whose change isn't in Jira.
pub fn edit_mark(key: &StoryKey, s: &Snapshot) -> Option<&'static str> {
    let edit = s.edits.iter().find(|edit| edit.key == *key)?;
    Some(match edit.stage {
        EditStage::Writing => "change not saved",
        EditStage::Saving => "saving a change",
        EditStage::Unclear => "change unclear",
    })
}

/// How far it is, in a word or two.
fn state(stage: &UnsavedStage) -> &'static str {
    match stage {
        UnsavedStage::Writing => "draft",
        UnsavedStage::AiWrites(_) => "AI is writing",
        UnsavedStage::AiStopped(_) => "needs a look",
        UnsavedStage::Saving => "saving",
        UnsavedStage::Unclear => "unclear",
        UnsavedStage::NotFound => "not found",
        UnsavedStage::Refused(_) => "refused",
        UnsavedStage::Created(_) => "created",
    }
}

/// `first` is the status that new stories get, as far as we know.
fn card(story: &Unsaved, first: Option<&crate::domain::StatusId>) -> Story {
    Story {
        id: IssueId(story.id.to_string()),
        key: StoryKey(format!("{PREFIX}{}", story.id)),
        title: story.name().into(),
        kind: story.kind.clone(),
        status: Status {
            id: first.cloned().unwrap_or_default(),
            name: state(&story.stage).into(),
        },
        epic: None,
        sub_task_of: None,
        assignee: None,
        points: story.estimate,
        sprint: story.sprint,
        rank: u32::MAX,
        description: String::new(),
        criteria: Vec::new(),
        comments: Vec::new(),
        readiness: Readiness::Unknown,
    }
}
