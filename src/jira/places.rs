//! Where stories are right now, for changes that depend on it.

use std::collections::HashSet;

use serde_json::Value;

use super::client::NotRead;
use super::clock::Moment;
use super::cursor::End;
use super::lists::{Mode, Source};
use super::outline::Outline;
use super::own::Own;
use super::reading::{Job, MOST_NAMED, path, read_until};
use super::stories::{is_epic, key, story};
use super::wire::{number, text};
use super::writer::Writer;
use crate::domain::{IssueId, Story, StoryKey};
use crate::ports::PortError;

/// Enough to tell stories from sub-tasks and epics.
const FIELDS: &str = "issuetype,parent";

/// A sprint, or the backlog for `None`, just as Jira sent it. A board without
/// sprints can be like a sprint, and then it has all stories but those of its
/// backlog.
pub(super) struct Members {
    sprint: Option<u64>,
    parts: Vec<Part>,
    /// The backlog, if its stories don't count.
    without: Option<Part>,
}

/// One of the lists that make it up.
struct Part {
    source: Source,
    rows: Vec<Row>,
    /// When its first page arrived. `None` if that doesn't count any more.
    began: Option<Moment>,
}

struct Row {
    story: Story,
    /// When its page arrived. `None` if that doesn't count any more.
    seen: Option<Moment>,
}

impl Members {
    pub fn empty(sprint: Option<u64>) -> Self {
        Self {
            sprint,
            parts: Vec::new(),
            without: None,
        }
    }

    pub fn sprint(&self) -> Option<u64> {
        self.sprint
    }

    fn rows(&self) -> impl Iterator<Item = &Row> {
        let rows = self.parts.iter().flat_map(|part| &part.rows);
        rows.filter(|row| !self.is_left_out(&row.story.id))
    }

    fn is_left_out(&self, id: &IssueId) -> bool {
        let mut without = self.without.iter().flat_map(|part| &part.rows);
        without.any(|row| row.story.id == *id)
    }

    pub fn find(&self, id: &IssueId) -> Option<&Story> {
        let mut stories = self.rows().map(|row| &row.story);
        stories.find(|story| story.id == *id)
    }

    pub fn has(&self, id: &IssueId) -> bool {
        self.find(id).is_some()
    }

    /// The stories in rank order.
    pub fn stories(&self) -> Vec<Story> {
        let mut ids = HashSet::new();
        let stories = self.rows().map(|row| &row.story);
        let stories = stories.filter(|story| ids.insert(&story.id)).zip(0..);
        let ranked = stories.map(|(story, rank)| Story {
            sprint: self.sprint,
            rank,
            ..story.clone()
        });
        ranked.collect()
    }

    /// When the page with this story arrived. If two pages of a list have it, it
    /// moved while they were read, so neither counts. That the backlog lacks it is
    /// as old as the first page of that.
    pub fn seen(&self, id: &IssueId) -> Option<Moment> {
        let is_it = |row: &&Row| row.story.id == *id;
        let mut parts = self.parts.iter();
        let part = parts.find(|part| part.rows.iter().any(|row| is_it(&row)))?;
        let mut rows = part.rows.iter().filter(is_it);
        let seen = rows.next()?.seen;
        let seen = seen.filter(|_| rows.next().is_none())?;
        match &self.without {
            Some(without) => without.began.map(|began| began.min(seen)),
            None => Some(seen),
        }
    }

    /// When Jira told that the story is in the backlog instead.
    pub fn seen_in_backlog(&self, id: &IssueId) -> Option<Moment> {
        let mut without = self.without.iter().flat_map(|part| &part.rows);
        without.find(|row| row.story.id == *id)?.seen
    }

    /// From now on, someone else may have moved them.
    pub fn is_outdated(&mut self) {
        for part in self.parts.iter_mut().chain(&mut self.without) {
            part.began = None;
            part.rows.iter_mut().for_each(|row| row.seen = None);
        }
    }
}

impl Writer<'_> {
    /// The stories of a sprint, or of the backlog for `None`. Lists can lag
    /// behind, but not for the named stories and those that we changed lately.
    pub(super) async fn members(
        &self,
        outline: &Outline,
        sprint: Option<u64>,
        named: &[IssueId],
    ) -> Result<Members, NotRead> {
        let mut sources = outline.sources(sprint).into_iter();
        // There are at most two. At the same time, neither gets old.
        let part = |source: Option<Source>| {
            Box::pin(async move {
                match source {
                    Some(source) => match self.part(source, named, None).await {
                        Err(failure)
                            if source == Source::Backlog
                                && failure.status == Some(400)
                                && outline.may_lack_backlog() =>
                        {
                            Ok(None)
                        }
                        read => read.map(Some),
                    },
                    None => Ok(None),
                }
            })
        };
        let (first, second) = tokio::try_join!(part(sources.next()), part(sources.next()))?;
        let is_beside = |part: &Part| part.source == Source::BesideBacklog;
        let (without, second) = if first.as_ref().is_some_and(is_beside) {
            (second, None)
        } else {
            (None, second)
        };
        Ok(Members {
            sprint,
            parts: first.into_iter().chain(second).collect(),
            without,
        })
    }

    /// Reads those parts again that have these stories, but only until it has
    /// found them. The rest stays as it was. Only the whole backlog tells that it
    /// lacks a story.
    pub(super) async fn read_again(
        &self,
        members: Members,
        ids: &[IssueId],
    ) -> Result<Members, NotRead> {
        let without = Box::pin(async {
            match members.without {
                Some(part) => self.part(part.source, ids, None).await.map(Some),
                None => Ok(None),
            }
        });
        let parts = Box::pin(async {
            let mut parts = Vec::new();
            for part in members.parts {
                let here = part.rows.iter().map(|row| &row.story.id);
                let here: Vec<IssueId> = here.filter(|id| ids.contains(id)).cloned().collect();
                parts.push(if here.is_empty() {
                    part
                } else {
                    self.part(part.source, ids, Some((here, part))).await?
                });
            }
            Ok(parts)
        });
        let (without, parts) = tokio::try_join!(without, parts)?;
        Ok(Members {
            sprint: members.sprint,
            parts,
            without,
        })
    }

    /// Reads one list, or only its pages up to some stories that it had before.
    async fn part(
        &self,
        source: Source,
        named: &[IssueId],
        before: Option<(Vec<IssueId>, Part)>,
    ) -> Result<Part, NotRead> {
        let named = self.with_recent(named);
        let job = Job {
            at: 0,
            mode: Mode::Full,
            path: path(self.board, source),
            fields: FIELDS.into(),
            named: Vec::new(),
        };
        let mut rows: Vec<Row> = Vec::new();
        let mut began = None;
        let is_enough = |page: &[Value]| {
            let seen = Some(self.now());
            began = began.or(seen);
            // Just as on the board, or a story would have other neighbors here.
            let is_listed = |item: &&Value| source.has_epics() || !is_epic(item);
            let stories = page.iter().filter(is_listed);
            let stories = stories.filter(|item| key(item).is_some());
            let stories = stories.filter_map(|item| story(item, None));
            rows.extend(stories.map(|story| Row { story, seen }));
            // The one behind the last of them counts too.
            let has = |id: &IssueId| {
                let at = rows.iter().position(|row| row.story.id == *id);
                at.is_some_and(|at| at + 1 < rows.len())
            };
            before.as_ref().is_some_and(|(ids, _)| ids.iter().all(has))
        };
        let listed = read_until(self.client, &job, &named, is_enough).await?;
        match (listed.end, before) {
            (End::Failed(failure), _) => return Err(failure),
            (End::Cut, Some((_, old))) => {
                let new: HashSet<IssueId> = rows.iter().map(|row| row.story.id.clone()).collect();
                let rest = old.rows.into_iter();
                rows.extend(rest.filter(|row| !new.contains(&row.story.id)));
            }
            _ => {}
        }
        Ok(Part {
            source,
            rows,
            began,
        })
    }

    /// Adds the stories that we changed lately, as many as fit into a request.
    fn with_recent(&self, named: &[IssueId]) -> Vec<IssueId> {
        let mut all = named.to_vec();
        let recent = self.own.ids(self.now()).into_iter();
        all.extend(recent.filter(|id| !named.contains(id)));
        all.truncate(MOST_NAMED);
        all
    }

    /// Where a story is that isn't in its list. The general address of a story
    /// doesn't tell its sprint, this one does.
    pub(super) async fn look_up(
        &self,
        outline: &Outline,
        id: &IssueId,
    ) -> Result<Whereabouts, PortError> {
        let path = format!("/rest/agile/1.0/issue/{id}");
        let fields = format!("sprint,{FIELDS}");
        let found: Value = self.client.get(&path, &[("fields", &fields)]).await?;
        let sprint = &found["fields"]["sprint"];
        let list = match (sprint, number(&sprint["id"])) {
            (Value::Null, _) if outline.has_sprints() => Some(None),
            (_, id) => id.map(Some),
        };
        let named = |list| (list, outline.list_name(list));
        let list = list.map(named).map(|(list, name)| {
            let name = text(&sprint["name"]).unwrap_or(name);
            (list, name)
        });
        Ok(Whereabouts {
            list,
            sub_task_of: story(&found, None).and_then(|story| story.sub_task_of),
        })
    }
}

/// Where Jira has a story.
pub(super) struct Whereabouts {
    /// A sprint or the backlog, and its name. `None` if Jira doesn't tell.
    list: Option<(Option<u64>, String)>,
    pub sub_task_of: Option<StoryKey>,
}

impl Whereabouts {
    /// Whether it is in this sprint, or in the backlog for `None`.
    pub fn is_in(&self, sprint: Option<u64>) -> bool {
        self.list.as_ref().is_some_and(|(list, _)| *list == sprint)
    }

    /// Whether it still is in a list that we took it from.
    pub fn is_from_us(&self, own: &Own, key: &StoryKey, now: Moment) -> bool {
        let list = self.list.as_ref();
        list.is_some_and(|(list, _)| own.has_left(key, *list, now))
    }

    /// The other list where it is for sure.
    pub fn elsewhere(&self, sprint: Option<u64>) -> Option<&str> {
        let (list, name) = self.list.as_ref()?;
        (*list != sprint).then_some(name)
    }
}
