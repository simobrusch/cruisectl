//! Which card is in which column.

use crate::domain::{Snapshot, Story, StoryKey};
use crate::ui::text::clean;

/// For stories whose column the board does not have.
const OTHER: &str = "Other";

pub(super) struct Column<'a> {
    pub name: &'a str,
    /// Whether Jira knows it, so that cards can be moved into it.
    is_real: bool,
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
        let column = |name, is_real, stories: Vec<&'a Story>| Column {
            name,
            is_real,
            total: stories.len(),
            cards: stories
                .into_iter()
                .filter(|story| matches(story, &filter))
                .collect(),
        };
        let mut columns: Vec<Column> = Vec::new();
        for name in &s.columns {
            // Of two columns with the same name the first gets the cards.
            let (inside, rest) = stories.into_iter().partition(|story| story.column == *name);
            columns.push(column(name, true, inside));
            stories = rest;
        }
        if !stories.is_empty() {
            columns.push(column(OTHER, false, stories));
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

    /// The column to the left that cards can be moved into.
    pub fn before(&self, column: usize) -> Option<usize> {
        column.checked_sub(1).filter(|index| self.is_real(*index))
    }

    /// The column to the right that cards can be moved into.
    pub fn after(&self, column: usize) -> Option<usize> {
        Some(column + 1).filter(|index| self.is_real(*index))
    }

    fn is_real(&self, index: usize) -> bool {
        self.columns.get(index).is_some_and(|column| column.is_real)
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
