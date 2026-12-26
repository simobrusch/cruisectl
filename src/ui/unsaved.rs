//! Shows the stories that aren't in Jira yet among the others.
//!
//! They become stories of the UI's snapshot, with keys that Jira can't have.
//! Nothing can be done with them but to open them.

use std::collections::HashSet;

use uuid::Uuid;

use crate::domain::{
    EditStage, IssueId, Readiness, Snapshot, Status, StatusId, Story, StoryKey, Unsaved,
    UnsavedEdit, UnsavedStage,
};

/// No key of Jira has a space.
const PREFIX: &str = "new ";
const NOT_SAVED: &str = "not saved";

/// The snapshot with a story for each unsaved one, behind all others. A change of
/// a story that isn't on the board any more gets one too.
pub fn among_others(snapshot: Snapshot) -> Snapshot {
    let first = snapshot.columns.first();
    let status = first.and_then(|column| column.statuses.first());
    let cards = snapshot.unsaved.iter().map(|story| card(story, status));
    let known: HashSet<&IssueId> = snapshot.stories.iter().map(|story| &story.id).collect();
    let is_known = !snapshot.columns.is_empty();
    let lost = snapshot.edits.iter();
    let lost = lost.filter(|edit| is_known && !known.contains(&edit.story));
    let lost = lost.map(|edit| card_of_edit(edit, status));
    let cards: Vec<Story> = cards.chain(lost).collect();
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

/// The key of a story that isn't on the board, but has a change of the user.
pub fn off_the_board(key: &StoryKey) -> Option<StoryKey> {
    let name = key.0.strip_prefix(PREFIX)?;
    let is_new = name.parse::<Uuid>().is_ok();
    (!is_new).then(|| StoryKey(name.into()))
}

pub fn is_saving(key: &StoryKey, s: &Snapshot) -> bool {
    behind(key, s).is_some_and(|story| story.stage == UnsavedStage::Saving)
}

/// What to show instead of the key.
pub fn key_text<'a>(key: &'a StoryKey, s: &'a Snapshot) -> &'a str {
    match behind(key, s).map(|story| &story.stage) {
        Some(UnsavedStage::Created(key)) => &key.0,
        _ => filter_text(key),
    }
}

/// What a filter looks at instead of the key.
pub fn filter_text(key: &StoryKey) -> &str {
    match key.0.strip_prefix(PREFIX) {
        Some(name) if name.parse::<Uuid>().is_err() => name,
        Some(_) => NOT_SAVED,
        None => &key.0,
    }
}

/// What to say on a story whose change isn't in Jira.
pub fn edit_mark(story: &Story, s: &Snapshot) -> Option<&'static str> {
    let edit = s.edits.iter().find(|edit| edit.story == story.id)?;
    Some(match edit.stage {
        EditStage::Writing => "change not saved",
        EditStage::Saving => "saving a change",
        EditStage::Unclear => "change unclear",
        EditStage::Replaced => "replaced a text",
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

fn card_of_edit(edit: &UnsavedEdit, first: Option<&StatusId>) -> Story {
    let key = StoryKey(format!("{PREFIX}{}", edit.key));
    blank(
        edit.story.clone(),
        key,
        &edit.title,
        (first, "not on the board"),
    )
}

/// `first` is the status that new stories get, as far as we know.
fn card(story: &Unsaved, first: Option<&StatusId>) -> Story {
    let id = IssueId(story.id.to_string());
    let key = StoryKey(format!("{PREFIX}{}", story.id));
    Story {
        kind: story.kind.clone(),
        points: story.estimate,
        sprint: story.sprint,
        ..blank(id, key, story.name(), (first, state(&story.stage)))
    }
}

fn blank(
    id: IssueId,
    key: StoryKey,
    title: &str,
    (status, name): (Option<&StatusId>, &str),
) -> Story {
    Story {
        id,
        key,
        title: title.into(),
        kind: String::new(),
        status: Status {
            id: status.cloned().unwrap_or_default(),
            name: name.into(),
        },
        epic: None,
        sub_task_of: None,
        assignee: None,
        points: None,
        sprint: None,
        rank: u32::MAX,
        description: String::new(),
        criteria: Vec::new(),
        comments: Vec::new(),
        readiness: Readiness::Unknown,
        updated: None,
        mark: None,
    }
}
