//! Which card is in which column.

use crate::domain::{Snapshot, StatusId, Story, StoryKey};
use crate::ui::text::clean;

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
        let mut stories: Vec<&Story> = s.stories.iter().filter(|x| is_active(x.sprint)).collect();
        stories.sort_by_key(|story| (story.rank, &story.key));

        let filter = filter.to_lowercase();
        let column = |name, target, stories: Vec<&'a Story>| Column {
            name,
            target,
            total: stories.len(),
            cards: stories
                .into_iter()
                .filter(|story| matches(story, &filter))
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

/// Whether the key, title or person contains the filter, which is lowercase.
fn matches(story: &Story, filter: &str) -> bool {
    let person = story.assignee.as_ref().map(|person| &person.name);
    [Some(&story.key.0), Some(&story.title), person]
        .into_iter()
        .flatten()
        .any(|text| clean(text).to_lowercase().contains(filter))
}
