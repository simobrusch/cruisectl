//! Everything in a sprint, also what the board doesn't show.
//!
//! A search tells which stories there are, and the stories themselves tell how
//! they are: the search can lag behind. Whatever can't be read is an error here,
//! because it would be lost from sight with the sprint.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::board::Board;
use super::client::Question;
use super::outline::Outline;
use super::reading::{BATCH, MOST_NAMED, read_batch};
use super::stories::{is_epic, story};
use super::wire::{issue_id, list, text, unexpected};
use super::writer::Writer;
use crate::domain::{IssueId, SprintContents, SprintItem};
use crate::ports::PortError;

const FIELDS: &str = "summary,issuetype,status,parent";
/// Jira sends as many at once if only the IDs are asked for.
const PAGE: usize = 1000;
/// More than any sprint has.
const MOST_PAGES: usize = 20;

impl Writer<'_> {
    pub async fn sprint_contents(&self, id: u64) -> Result<SprintContents, PortError> {
        let sprint = self.sprint(id).await?;
        // The columns say what is done, so they have to be the ones of now.
        let board = Board::read(self.client, self.board, None).await?;
        let outline = Outline::of_board(&board, Vec::new());
        let on_board = self.members(&outline, Some(id), &[]).await?.stories();
        let on_board: Vec<IssueId> = on_board.into_iter().map(|story| story.id).collect();

        let found = self.in_sprint(id).await?;
        // The board can lag too, and it knows only some of our own changes.
        let known: HashSet<&IssueId> = found.iter().collect();
        let doubted = on_board.iter().filter(|id| !known.contains(id));
        let gone = self.gone(id, doubted.cloned().collect()).await?;
        // In the order of the board, with the others behind.
        let mut ids = on_board.clone();
        ids.retain(|id| !gone.contains(id));
        add(&mut ids, found);
        let mut items = self.items(&outline, &ids, &on_board).await?;
        // A sub-task leaves with its story, but the search can be late with it.
        let is_alone = |item: &SprintItem| {
            let story = item.sub_task_of.as_ref();
            story.is_some_and(|story| items.iter().all(|x| x.key != *story))
        };
        let alone = items.iter().filter(|item| is_alone(item));
        let alone = alone.map(|item| item.id.clone()).collect();
        let gone = self.gone(id, alone).await?;
        items.retain(|item| !gone.contains(&item.id));
        let stories = items.iter().filter(|item| item.sub_task_of.is_none());
        let stories: Vec<IssueId> = stories.map(|item| item.id.clone()).collect();
        // In a team-managed project, Jira doesn't find sub-tasks by their sprint.
        let mut children = Vec::new();
        for some in stories.chunks(BATCH) {
            let query = format!("parent in ({})", joined(some));
            add(&mut children, self.search(&query, &[]).await?);
        }
        children.retain(|id| !ids.contains(id));
        let children = self.items(&outline, &children, &on_board).await?;
        // Whatever else has a parent isn't in the sprint because of it.
        items.extend(
            children
                .into_iter()
                .filter(|item| item.sub_task_of.is_some()),
        );
        Ok(SprintContents { sprint, items })
    }

    /// The IDs of what is in the sprint, whichever board shows it.
    async fn in_sprint(&self, sprint: u64) -> Result<Vec<IssueId>, PortError> {
        // The search may not know yet where we put these.
        let recent = self.own.ids(self.now());
        let (first, rest) = recent.split_at(recent.len().min(MOST_NAMED));
        let mut found = self.search(&format!("sprint = {sprint}"), first).await?;
        for some in rest.chunks(MOST_NAMED) {
            found.retain(|id| !some.contains(id));
            found.extend(self.still_in_sprint(sprint, some).await?);
        }
        Ok(found)
    }

    /// Those of these that aren't in the sprint any more.
    async fn gone(
        &self,
        sprint: u64,
        mut ids: Vec<IssueId>,
    ) -> Result<HashSet<IssueId>, PortError> {
        let mut here = HashSet::new();
        for some in ids.chunks(MOST_NAMED) {
            here.extend(self.still_in_sprint(sprint, some).await?);
        }
        ids.retain(|id| !here.contains(id));
        Ok(ids.into_iter().collect())
    }

    /// Those of these at most 50 stories that are in the sprint right now.
    pub(super) async fn still_in_sprint(
        &self,
        sprint: u64,
        ids: &[IssueId],
    ) -> Result<Vec<IssueId>, PortError> {
        let query = format!("sprint = {sprint} AND id in ({})", joined(ids));
        self.search(&query, ids).await
    }

    /// The search knows the `named` stories as they are now, which can be 50.
    async fn search(&self, query: &str, named: &[IssueId]) -> Result<Vec<IssueId>, PortError> {
        let mut body = json!({"jql": query, "fields": ["id"], "maxResults": PAGE});
        if !named.is_empty() {
            let numbers = named.iter().filter_map(|id| id.0.parse::<u64>().ok());
            body["reconcileIssues"] = numbers.collect();
        }
        let (mut found, mut known) = (Vec::new(), HashSet::new());
        for _ in 0..MOST_PAGES {
            let mut page: Value = self.client.read_by_post(Question::SEARCH, &body).await?;
            for issue in list(&mut page, "/issues")? {
                let id = issue_id(&issue).ok_or_else(unexpected)?;
                if known.insert(id.clone()) {
                    found.push(id);
                }
            }
            match page["nextPageToken"].as_str() {
                Some(next) => body["nextPageToken"] = json!(next),
                None => return Ok(found),
            }
        }
        Err(unexpected())
    }

    /// These stories as they are right now, in the same order.
    async fn items(
        &self,
        outline: &Outline,
        ids: &[IssueId],
        on_board: &[IssueId],
    ) -> Result<Vec<SprintItem>, PortError> {
        let mut items = Vec::new();
        for some in ids.chunks(BATCH) {
            let batch = read_batch(self.client, some, FIELDS).await?;
            for id in some {
                let issue = batch
                    .items
                    .iter()
                    .find(|x| issue_id(x).as_ref() == Some(id));
                items.push(item(outline, issue.ok_or_else(unreadable)?, on_board)?);
            }
        }
        Ok(items)
    }
}

fn item(outline: &Outline, issue: &Value, on_board: &[IssueId]) -> Result<SprintItem, PortError> {
    let story = story(issue, None).ok_or_else(unexpected)?;
    let category = text(&issue["fields"]["status"]["statusCategory"]["key"]);
    // An epic can be in a sprint, but no board shows it as a story.
    let is_on_board = on_board.contains(&story.id) && !is_epic(issue);
    // This board counts what is in its last column. A status that it doesn't have
    // is only done where another board shows the story.
    let is_done = outline
        .is_done(&story.status.id)
        .unwrap_or_else(|| !is_on_board && category.as_deref() == Some("done"));
    Ok(SprintItem {
        id: story.id,
        key: story.key,
        title: story.title,
        is_done,
        sub_task_of: story.sub_task_of,
        is_on_board,
    })
}

/// Adds those that aren't there yet.
fn add(ids: &mut Vec<IssueId>, more: impl IntoIterator<Item = IssueId>) {
    let known: HashSet<IssueId> = ids.iter().cloned().collect();
    ids.extend(more.into_iter().filter(|id| !known.contains(id)));
}

fn joined(ids: &[IssueId]) -> String {
    let ids: Vec<&str> = ids.iter().map(|id| id.0.as_str()).collect();
    ids.join(",")
}

fn unreadable() -> PortError {
    let text = "Jira doesn't show every story of this sprint right now. Try again in a moment.";
    PortError::NotYet(text.into())
}
