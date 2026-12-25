//! The stories in their sprints, and what each row says.

use ratatui::text::Span;

use crate::domain::{BoardKind, ItemRef, Readiness, Snapshot, Story, StoryKey, is_unstarted};
use crate::ui::hits::Spot;
use crate::ui::screens::list::Entry;
use crate::ui::screens::table::Group;
use crate::ui::screens::words::{count, marked_title, story_key};
use crate::ui::text::clean;
use crate::ui::theme::Theme;
use crate::ui::unsaved::is_unsaved;

const NO_BACKLOG: &str = "No stories in the backlog.";

pub(super) struct Row<'a> {
    pub story: &'a Story,
    /// The key with a mark while a change is on its way.
    key: String,
    title: String,
    /// The readiness of an unstarted story, otherwise its column.
    state: String,
}

impl Entry for Row<'_> {
    type Id = StoryKey;

    fn id(&self) -> StoryKey {
        self.story.key.clone()
    }

    fn spot(&self) -> Spot {
        Spot::Item(ItemRef::Story(self.story.key.clone()))
    }

    fn texts(&self) -> Vec<&str> {
        let person = self.story.assignee.as_ref().map(|p| p.name.as_str());
        let texts = [&self.key, &self.title, &self.state];
        texts
            .map(String::as_str)
            .into_iter()
            .chain(person)
            .collect()
    }
}

/// The rows of the sprint, board or backlog that the story is in, as far as Jira has
/// them.
pub(super) fn section_of<'a>(s: &'a Snapshot, key: &StoryKey) -> Option<Vec<Row<'a>>> {
    let story = s.stories.iter().find(|story| story.key == *key)?;
    Some(rows(s, |other| {
        let is_beside =
            other.sprint == story.sprint && s.is_in_backlog(other) == s.is_in_backlog(story);
        is_beside && !is_unsaved(&other.key)
    }))
}

/// The active sprints, the future ones, and the stories without a sprint. No
/// story is left out: those of a sprint that Jira did not name come last. A
/// board without sprints stands above its backlog, if it has one.
pub(super) fn groups(s: &Snapshot) -> Vec<Group<Row<'_>>> {
    if !s.board.has_sprints() {
        return groups_without_sprints(s);
    }
    let (active, future): (Vec<_>, Vec<_>) = s.sprints.iter().partition(|sprint| sprint.active);
    let sprints = active.into_iter().chain(future);
    let sprints = sprints.map(|sprint| {
        let rows = rows(s, |story| story.sprint == Some(sprint.id));
        let active = if sprint.active { "active, " } else { "" };
        Group {
            name: clean(&sprint.name),
            note: active.to_string() + &total(&rows),
            entries: rows,
            empty: "No stories in this sprint.",
        }
    });
    let rest = rows(s, |story| story.sprint.is_none());
    let backlog = group("Backlog", rest, NO_BACKLOG);
    let is_known = |id| s.sprints.iter().any(|sprint| sprint.id == id);
    let others = rows(s, |story| story.sprint.is_some_and(|id| !is_known(id)));
    let others = (!others.is_empty()).then(|| group("Other sprints", others, ""));
    sprints.chain([backlog]).chain(others).collect()
}

fn groups_without_sprints(s: &Snapshot) -> Vec<Group<Row<'_>>> {
    if s.board.has_backlog() {
        let on_board = rows(s, |story| !s.is_in_backlog(story));
        let backlog = rows(s, |story| s.is_in_backlog(story));
        return vec![
            group("Board", on_board, "No stories on the board."),
            group("Backlog", backlog, NO_BACKLOG),
        ];
    }
    let name = if s.board == BoardKind::Unclear {
        "Board and backlog"
    } else {
        "All stories"
    };
    vec![group(name, rows(s, |_| true), "No stories.")]
}

fn group<'a>(name: &str, entries: Vec<Row<'a>>, empty: &'static str) -> Group<Row<'a>> {
    Group {
        name: name.into(),
        note: total(&entries),
        entries,
        empty,
    }
}

fn rows(s: &Snapshot, belongs: impl Fn(&Story) -> bool) -> Vec<Row<'_>> {
    let stories = s.stories.iter().filter(|story| belongs(story));
    let mut stories: Vec<&Story> = stories.collect();
    stories.sort_by_key(|story| (story.sprint, story.rank, &story.key));
    let row = |story| Row {
        story,
        key: story_key(&story.key, s),
        title: marked_title(story, s),
        state: state(s, story),
    };
    stories.into_iter().map(row).collect()
}

fn state(s: &Snapshot, story: &Story) -> String {
    let is_unstarted = is_unstarted(s, story);
    let text = match story.readiness {
        Readiness::Ready if is_unstarted => "ready",
        Readiness::Unclear(_) if is_unstarted => "unclear",
        Readiness::TooBig(_) if is_unstarted => "too big",
        _ => &story.status.name,
    };
    clean(text)
}

/// Such as `3 stories, 8 points, 1 without an estimate`. Sub-tasks are left out,
/// because the story carries the estimate.
fn total(rows: &[Row]) -> String {
    let stories = rows.iter().map(|row| row.story);
    let stories: Vec<&Story> = stories.filter(|x| x.sub_task_of.is_none()).collect();
    let number_of = count(stories.len(), "story", "stories");
    let points: f32 = stories.iter().filter_map(|story| story.points).sum();
    #[expect(clippy::float_cmp, reason = "only exactly one is singular")]
    let word = if points == 1.0 { "point" } else { "points" };
    let total = format!("{number_of}, {} {word}", number(points));
    let open = stories.iter().filter(|x| x.points.is_none()).count();
    if open == 0 {
        return total;
    }
    format!("{total}, {open} without an estimate")
}

/// Such as `3 pts`. The spaces keep the numbers below each other.
fn points(story: &Story) -> String {
    match story.points.map(number) {
        Some(1.0) => "1 pt ".into(),
        Some(points) => format!("{points} pts"),
        None => "–    ".into(),
    }
}

/// Without the small errors of adding fractions.
fn number(points: f32) -> f32 {
    // The sum of nothing is -0.
    (points * 100.0).round() / 100.0 + 0.0
}

pub(super) fn cells(row: &Row, theme: Theme) -> Vec<Span<'static>> {
    let story = row.story;
    let person = story.assignee.as_ref().map(|p| clean(&p.name));
    let state = match story.readiness {
        Readiness::Unclear(_) | Readiness::TooBig(_) if row.state != clean(&story.status.name) => {
            theme.warning()
        }
        _ => theme.dim(),
    };
    vec![
        Span::raw(row.key.clone()),
        Span::raw(row.title.clone()),
        Span::raw(person.unwrap_or_default()),
        Span::styled(row.state.clone(), state),
        Span::raw(points(story)),
    ]
}
