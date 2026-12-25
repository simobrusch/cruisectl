//! Which card is in which column.

use super::filter::Filter;
use crate::domain::{Limits, Snapshot, StatusId, Story, StoryKey};
use crate::ui::hits::ColumnId;
use crate::ui::unsaved::is_unsaved;

/// For stories with a status that no column has.
const OTHER: &str = "Other";

pub(super) struct Column<'a> {
    pub name: &'a str,
    /// The status that cards get here; `None` if none can be moved into it.
    pub target: Option<&'a StatusId>,
    /// The cards that match the filter, by rank.
    pub cards: Vec<&'a Story>,
    /// The number of cards without the filter.
    pub total: usize,
    pub limits: Limits,
    /// The number that the limits are for: without the filter, and only what
    /// Jira counts too.
    pub counted: usize,
    /// How many of those match the filter.
    pub found: usize,
}

impl Column<'_> {
    pub fn is_over(&self) -> bool {
        let most = self.limits.most;
        most.is_some_and(|most| self.counted > to_size(most))
    }

    /// The least number of cards, if there are fewer.
    pub fn missed(&self) -> Option<u32> {
        let least = self.limits.least;
        least.filter(|least| self.counted < to_size(*least))
    }
}

fn to_size(limit: u32) -> usize {
    usize::try_from(limit).unwrap_or(usize::MAX)
}

pub(super) struct Board<'a> {
    pub columns: Vec<Column<'a>>,
}

impl<'a> Board<'a> {
    pub fn new(s: &'a Snapshot, filter: &str) -> Self {
        let is_active = |id| s.sprints.iter().any(|x| x.active && Some(x.id) == id);
        let is_here = |story: &&Story| {
            if s.board.has_sprints() {
                is_active(story.sprint)
            } else {
                !s.is_in_backlog(story)
            }
        };
        let mut stories: Vec<&Story> = s.stories.iter().filter(is_here).collect();
        stories.sort_by_key(|story| (story.rank, &story.key));

        let filter = Filter::new(filter, &s.me);
        let column = |name, target, limits: Limits, stories: Vec<&'a Story>| {
            let count = |stories: &[&Story]| {
                let stories = stories.iter().filter(|story| !is_unsaved(&story.key));
                let is_counted = |x: &&&Story| !limits.skips_sub_tasks || x.sub_task_of.is_none();
                stories.filter(is_counted).count()
            };
            let (total, counted) = (stories.len(), count(&stories));
            let cards = stories.into_iter();
            let cards: Vec<&Story> = cards.filter(|story| filter.matches(story)).collect();
            Column {
                name,
                target,
                total,
                limits,
                counted,
                found: count(&cards),
                cards,
            }
        };
        let mut columns: Vec<Column> = Vec::new();
        let shown = s.columns.iter().enumerate();
        for (index, known) in shown.filter(|(index, _)| Some(*index) != s.backlog_column()) {
            let is_inside = |story: &&Story| s.column_of(story) == Some(index);
            let (inside, rest) = stories.into_iter().partition(is_inside);
            columns.push(column(
                &known.name,
                known.statuses.first(),
                known.limits,
                inside,
            ));
            stories = rest;
        }
        if !stories.is_empty() {
            columns.push(column(OTHER, None, Limits::default(), stories));
        }
        Self { columns }
    }

    /// Names can repeat.
    pub fn id(&self, index: usize) -> ColumnId {
        let name = self.columns[index].name;
        let before = self.columns[..index].iter();
        let same = before.filter(|column| column.name == name).count();
        ColumnId(name.into(), same)
    }

    pub fn find(&self, ColumnId(name, same): &ColumnId) -> Option<usize> {
        let columns = self.columns.iter().enumerate();
        let mut named = columns.filter(|(_, column)| column.name == name);
        named.nth(*same).map(|(index, _)| index)
    }

    pub fn has_no_cards(&self) -> bool {
        self.columns.iter().all(|column| column.cards.is_empty())
    }

    /// The column and the row of a card.
    pub fn place_of(&self, key: &StoryKey) -> Option<(usize, usize)> {
        self.columns.iter().enumerate().find_map(|(index, column)| {
            let row = column.cards.iter().position(|story| story.key == *key)?;
            Some((index, row))
        })
    }

    /// The nearest column to the left that cards can be moved into.
    pub fn before(&self, column: usize) -> Option<usize> {
        (0..column).rev().find(|index| self.is_open(*index))
    }

    /// The nearest column to the right that cards can be moved into.
    pub fn after(&self, column: usize) -> Option<usize> {
        (column + 1..self.columns.len()).find(|index| self.is_open(*index))
    }

    fn is_open(&self, index: usize) -> bool {
        self.columns[index].target.is_some()
    }
}
