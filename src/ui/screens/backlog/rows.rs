//! The stories in their sprints, and what each row says.

use ratatui::text::Span;

use crate::domain::{
    BoardKind, ItemRef, Readiness, Snapshot, Sprint, Story, StoryKey, is_unstarted,
};
use crate::ui::hits::Spot;
use crate::ui::screens::list::Entry;
use crate::ui::screens::table::Group;
use crate::ui::screens::words::{count, marked_title, story_key};
use crate::ui::text::{clean, fit};
use crate::ui::theme::Theme;
use crate::ui::unsaved::is_unsaved;

const NO_BACKLOG: &str = "No stories in the backlog.";
const BACKLOG: &str = "Backlog";
/// Columns for a name in a list to choose from, so that what tells it apart from
/// another one still fits behind it.
const NAME: usize = 30;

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

/// What the name of a group stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum List {
    Sprint(u64),
    Backlog,
    Board,
    /// The board has only one list.
    All,
    /// Sprints that Jira did not name.
    Unknown,
}

pub(super) fn list_of(s: &Snapshot, story: &Story) -> List {
    if !s.board.has_backlog() {
        return List::All;
    }
    match story.sprint {
        _ if s.is_in_backlog(story) => List::Backlog,
        Some(id) if s.sprints.iter().any(|sprint| sprint.id == id) => List::Sprint(id),
        _ if s.board.has_sprints() => List::Unknown,
        _ => List::Board,
    }
}

/// The lists in the order of [`groups`].
pub(super) fn lists(s: &Snapshot) -> Vec<List> {
    if s.board.has_sprints() {
        let sprints = in_order(s).map(|sprint| List::Sprint(sprint.id));
        return sprints.chain([List::Backlog, List::Unknown]).collect();
    }
    if s.board.has_backlog() {
        return vec![List::Board, List::Backlog];
    }
    vec![List::All]
}

/// The active sprints come first.
fn in_order(s: &Snapshot) -> impl Iterator<Item = &Sprint> {
    let of = |active| s.sprints.iter().filter(move |x| x.active == active);
    of(true).chain(of(false))
}

/// Whether one of the stories can be ranked before the other.
pub(super) fn shares_list(s: &Snapshot, one: &Story, other: &Story) -> bool {
    one.sprint == other.sprint && s.is_in_backlog(one) == s.is_in_backlog(other)
}

/// The rows of the sprint, board or backlog that the story is in, as far as Jira has
/// them.
pub(super) fn section_of<'a>(s: &'a Snapshot, key: &StoryKey) -> Option<Vec<Row<'a>>> {
    let story = s.stories.iter().find(|story| story.key == *key)?;
    Some(rows(s, |other| {
        shares_list(s, story, other) && !is_unsaved(&other.key)
    }))
}

/// The active sprints, the future ones, and the stories without a sprint. No
/// story is left out: those of a sprint that Jira did not name come last. A
/// board without sprints stands above its backlog, if it has one.
pub(super) fn groups(s: &Snapshot) -> Vec<Group<Row<'_>>> {
    if !s.board.has_sprints() {
        return groups_without_sprints(s);
    }
    let sprints = in_order(s).map(|sprint| {
        let rows = rows(s, |story| story.sprint == Some(sprint.id));
        let active = if sprint.active { "active, " } else { "" };
        let id = id_if_needed(&s.sprints, sprint);
        let id = id.map_or_else(String::new, |id| format!("{id}, "));
        Group {
            name: clean(&sprint.name),
            note: format!("{id}{active}{}", total(&rows)),
            entries: rows,
            empty: "No stories in this sprint.",
        }
    });
    let rest = rows(s, |story| story.sprint.is_none());
    let backlog = group(BACKLOG, rest, NO_BACKLOG);
    let is_known = |id| s.sprints.iter().any(|sprint| sprint.id == id);
    let others = rows(s, |story| story.sprint.is_some_and(|id| !is_known(id)));
    let others = (!others.is_empty()).then(|| group("Other sprints", others, ""));
    sprints.chain([backlog]).chain(others).collect()
}

/// The heading of a list for a line of a menu.
pub(super) fn label(group: &Group<Row>) -> String {
    format!("{}  {}", short(&group.name), group.note)
}

fn short(name: &str) -> String {
    fit(clean(name).trim(), NAME)
}

/// The ID in Jira, if another list looks the same by its name. Sprints of two
/// teams on one board often do, and they can agree in all numbers as well.
pub(in crate::ui) fn id_if_needed(sprints: &[Sprint], sprint: &Sprint) -> Option<String> {
    let name = short(&sprint.name);
    let others = sprints.iter().filter(|other| other.id != sprint.id);
    let mut names = others.map(|other| short(&other.name));
    let is_needed = name == BACKLOG || names.any(|other| other == name);
    is_needed.then(|| format!("ID {}", sprint.id))
}

fn groups_without_sprints(s: &Snapshot) -> Vec<Group<Row<'_>>> {
    if s.board.has_backlog() {
        let on_board = rows(s, |story| !s.is_in_backlog(story));
        let backlog = rows(s, |story| s.is_in_backlog(story));
        return vec![
            group("Board", on_board, "No stories on the board."),
            group(BACKLOG, backlog, NO_BACKLOG),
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
