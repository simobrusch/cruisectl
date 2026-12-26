//! New stories in the demo.

use uuid::Uuid;

use super::data;
use crate::domain::{
    Choice, Created, FormField, FormKind, IssueId, NewStory, Readiness, Story, StoryForm, StoryKey,
    is_empty,
};
use crate::ports::{JiraData, PortError};

const PROJECT: &str = "PAY";
const KINDS: [&str; 3] = ["Story", "Bug", "Task"];
/// The demo has no numbers above this.
const FIRST_NUMBER: u64 = 201;

pub(super) fn form(kind: Option<&str>) -> Result<StoryForm, PortError> {
    let kind = kind.unwrap_or(KINDS[0]);
    if !KINDS.contains(&kind) {
        return Err(PortError::Refused(format!("There is no work type {kind}.")));
    }
    let field = |id: &str, name: &str, kind, is_required| FormField {
        id: id.into(),
        name: name.into(),
        kind,
        is_required,
    };
    let priorities = ["High", "Medium", "Low"].map(|name| Choice {
        via: name.to_lowercase(),
        label: name.into(),
    });
    let mut fields = vec![
        field("labels", "Labels", FormKind::Labels, false),
        field("parent", "Epic", FormKind::Parent, false),
    ];
    if kind == "Bug" {
        let priorities = FormKind::One(priorities.into());
        fields.insert(0, field("priority", "Priority", priorities, true));
    }
    Ok(StoryForm {
        project: PROJECT.into(),
        kinds: KINDS.map(String::from).into(),
        kind: kind.into(),
        fields,
        cannot: Vec::new(),
        text: None,
        has_estimate: true,
    })
}

/// Puts the story at the end of the backlog.
pub(super) fn create(data: &mut JiraData, new: &NewStory) -> Result<Created, PortError> {
    let form = form(Some(&new.kind))?;
    let missing = form.missing(&new.fields).join(", ");
    if !missing.is_empty() {
        let why = format!("Jira wants {missing} for a {}. Fill it in first.", new.kind);
        return Err(PortError::Refused(why));
    }
    let numbers = data.stories.iter().filter_map(|story| {
        let (_, number) = story.key.0.rsplit_once('-')?;
        number.parse::<u64>().ok()
    });
    let number = numbers
        .max()
        .map_or(FIRST_NUMBER, |x| FIRST_NUMBER.max(x + 1));
    let backlog = data.stories.iter().filter(|story| story.sprint.is_none());
    let rank = backlog.map(|story| story.rank).max().unwrap_or(0) + 1;
    let status = data
        .columns
        .first()
        .and_then(|column| column.statuses.first());
    let status = status.and_then(data::status_of).unwrap_or_default();
    let epic = new.fields.get("parent").filter(|value| !is_empty(value));
    let epic = epic.and_then(|value| value["key"].as_str());
    let id = IssueId(format!("10{number}"));
    let key = StoryKey(format!("{PROJECT}-{number}"));
    data.stories.push(Story {
        id: id.clone(),
        key: key.clone(),
        title: new.title.clone(),
        kind: new.kind.clone(),
        status,
        epic: epic.map(|key| StoryKey(key.into())),
        sub_task_of: None,
        assignee: None,
        points: new.estimate,
        sprint: None,
        rank,
        description: new.text.clone(),
        criteria: Vec::new(),
        comments: Vec::new(),
        readiness: Readiness::Unknown,
        updated: None,
        mark: None,
    });
    let is_known = |id: &String| form.fields.iter().any(|field| field.id == *id);
    let given = new.fields.iter().filter(|(_, value)| !is_empty(value));
    let left_out = given.map(|(id, _)| id.clone()).filter(|id| !is_known(id));
    Ok(Created {
        id,
        key,
        left_out: left_out.collect(),
        has_estimate: new.estimate.is_some(),
    })
}

pub(super) fn estimate(data: &mut JiraData, id: &IssueId, points: f32) -> Result<(), PortError> {
    let story = data.stories.iter_mut().find(|story| story.id == *id);
    let story = story.ok_or_else(|| PortError::Refused(format!("{id} doesn't exist.")))?;
    story.points = Some(points);
    Ok(())
}

/// The story with one of these marks.
pub(super) fn find(made: &[(Uuid, Created)], marks: &[Uuid]) -> Option<(Uuid, Created)> {
    let mut made = made.iter();
    made.find(|(mark, _)| marks.contains(mark)).cloned()
}
