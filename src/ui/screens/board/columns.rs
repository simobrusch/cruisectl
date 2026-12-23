//! Which card is in which column.

use super::filter::Filter;
use crate::domain::{Snapshot, StatusId, Story, StoryKey};
use crate::ui::hits::ColumnId;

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
}

pub(super) struct Board<'a> {
    pub columns: Vec<Column<'a>>,
}

impl<'a> Board<'a> {
    pub fn new(s: &'a Snapshot, filter: &str) -> Self {
        let is_active = |id| s.sprints.iter().any(|x| x.active && Some(x.id) == id);
        let is_here = |story: &&Story| !s.board.has_sprints() || is_active(story.sprint);
        let mut stories: Vec<&Story> = s.stories.iter().filter(is_here).collect();
        stories.sort_by_key(|story| (story.rank, &story.key));

        let filter = Filter::new(filter, &s.me);
        let column = |name, target, stories: Vec<&'a Story>| Column {
            name,
            target,
            total: stories.len(),
            cards: stories
                .into_iter()
                .filter(|story| filter.matches(story))
                .collect(),
        };
        let mut columns: Vec<Column> = Vec::new();
        for (index, known) in s.columns.iter().enumerate() {
            let is_inside = |story: &&Story| s.column_of(story) == Some(index);
            let (inside, rest) = stories.into_iter().partition(is_inside);
            columns.push(column(&known.name, known.statuses.first(), inside));
            stories = rest;
        }
        if !stories.is_empty() {
            columns.push(column(OTHER, None, stories));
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
