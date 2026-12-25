//! What each part of the last frame stands for, so that it can be clicked.
//!
//! Whoever draws something adds its area here. A target names what is meant,
//! such as the key of a story and never the number of a row, because the data
//! can change between the frame and the click.

use std::cell::RefCell;
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent};
use jiff::Timestamp;
use ratatui::layout::{Position, Rect};
use uuid::Uuid;

use super::Cmd;
use super::layout::{Border, PaneId};
use crate::domain::{Action, ItemRef, Snapshot, StoryKey};
use crate::protocol::UndoOffer;

/// What a click does.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// Nothing, and it hides what lies behind.
    Nothing,
    /// The same as the key for the command.
    Cmd(Cmd),
    /// The same for a command that changes something, and what it was about to
    /// do when it was drawn.
    Change(Cmd, Box<Plan>),
    /// The same as typing this command.
    Typed(&'static str),
    /// Undoes this change, if it is still the latest one.
    Undo(UndoOffer),
    /// Restarts a stopped engine, whatever its key is.
    Restart,
    /// The list of everything that can be done now.
    Menu,
    /// The same as this key, in the prompt or in a dialog.
    Key(KeyEvent),
    /// Writes this into the prompt.
    Text(&'static str),
    /// Fills in this command.
    Completion(&'static str),
    /// Puts the cursor into a text of which `limit` columns are visible.
    Input { text: String, limit: usize },
    /// Selects something on the screen.
    Spot(Spot),
    /// Selects the row, or opens the link with this number in it.
    Row(RowId, Option<usize>),
    /// Opens this, wherever the user is.
    Item(ItemRef),
    /// Opens a shell in this folder.
    Folder(PathBuf),
    /// The option of a dialog with this ID.
    Choice(String),
    /// A row of the form for a new story or a comment, of whose value `limit` columns are
    /// visible.
    Field { row: usize, limit: usize },
    /// Does this with a story that Jira doesn't show.
    Unsaved(Uuid, StoryStep),
    /// Goes on with a comment or logged time that Jira doesn't have.
    Post(Uuid),
    /// Does this with a sprint.
    Sprint(SprintStep),
    /// Moves stories to the sprint with this name or to the backlog, if that would
    /// still do the same.
    ToSprint(String, Box<Plan>),
    /// A part that the wheel can scroll.
    Pane(Pane),
    /// Chooses the pane, or moves it.
    Title(PaneId),
    /// Makes the panes beside it larger or smaller.
    Border(Border),
    /// Opens the tab of panes with this place in the line.
    PaneTab(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoryStep {
    LookAgain,
    CreateAnyway,
    Drop,
    /// Stops the AI that writes it.
    StopAi,
}

/// The sprints are named by their IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SprintStep {
    Create,
    Start(u64),
    Complete(u64),
}

/// What a command would send, and from where the stories would leave.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub action: Action,
    /// The sprints of its stories. "Last" is a place in each of them, which the
    /// action itself does not name.
    sprints: Vec<Option<u64>>,
}

impl Plan {
    pub fn new(action: Action, s: &Snapshot) -> Self {
        let is_moved = |key: &StoryKey| match &action {
            Action::Rank { key: moved, .. } | Action::MoveStory { key: moved, .. } => moved == key,
            Action::SetSprint { keys, .. } => keys.contains(key),
            Action::Undo { .. } | Action::SkipUndo => false,
        };
        let stories = s.stories.iter().filter(|story| is_moved(&story.key));
        let sprints = stories.map(|story| story.sprint).collect();
        Self { action, sprints }
    }
}

/// Something on a screen that can be selected.
#[derive(Debug, Clone, PartialEq)]
pub enum Spot {
    Item(ItemRef),
    /// An entry of the log: its time, and how many older ones have the same.
    Entry(Timestamp, usize),
    /// The name of a section, or a hint at what is hidden. It leads to an item
    /// but does not open it.
    Near(Box<Spot>),
    Column(ColumnId),
    Session(Uuid),
    /// A row in the output of a session.
    Output(Uuid, RowId),
}

/// A row of a text, described by what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowId {
    pub part: String,
    /// Rows from the start of the part.
    pub offset: usize,
    pub text: String,
}

/// A column of the board: its name, and how many before it have the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnId(pub String, pub usize);

/// What the wheel scrolls.
#[derive(Debug, Clone, PartialEq)]
pub enum Pane {
    /// The only list of a screen.
    List,
    Column(ColumnId),
    /// The terminal of this session.
    Session(Uuid),
    /// The text of the detail view.
    Text,
    Help,
    Dialog,
}

impl Spot {
    /// Something that leads to this one.
    #[must_use]
    pub fn near(self) -> Self {
        Self::Near(Box::new(self))
    }
}

impl Target {
    pub fn key(code: KeyCode) -> Self {
        Self::Key(KeyEvent::from(code))
    }

    /// Whether it belongs to a prompt or a dialog and not to a screen.
    pub fn is_for_text(&self) -> bool {
        matches!(
            self,
            Self::Key(_) | Self::Text(_) | Self::Completion(_) | Self::Input { .. }
        )
    }

    pub fn item(item: ItemRef) -> Self {
        Self::Spot(Spot::Item(item))
    }
}

#[derive(Debug, Clone)]
pub struct Hit {
    pub area: Rect,
    pub target: Target,
}

/// The areas of one frame, in places of the whole window. Of those that lie on
/// top of each other, the last one counts.
#[derive(Debug, Default)]
pub struct Hits(RefCell<Vec<Hit>>);

impl Hits {
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    /// Leaves none here.
    #[must_use]
    pub fn take(&self) -> Self {
        Self(RefCell::new(self.0.take()))
    }

    pub fn add(&self, area: Rect, target: Target) {
        if !area.is_empty() {
            self.0.borrow_mut().push(Hit { area, target });
        }
    }

    /// Parts of a row that stand beside each other, each with its columns.
    pub fn add_row(&self, row: Rect, parts: impl IntoIterator<Item = (usize, Option<Target>)>) {
        let mut x = row.x;
        for (columns, target) in parts {
            let width = u16::try_from(columns).unwrap_or(u16::MAX);
            let area = Rect { x, width, ..row }.intersection(row);
            if let Some(target) = target {
                self.add(area, target);
            }
            x = x.saturating_add(width);
        }
    }

    /// What was drawn on top there.
    pub fn at(&self, place: Position) -> Option<Hit> {
        let hits = self.0.borrow();
        let hit = hits.iter().rev().find(|hit| hit.area.contains(place));
        hit.cloned()
    }

    /// What the wheel scrolls there. Nothing behind a dialog.
    pub fn pane_at(&self, place: Position) -> Option<Pane> {
        let hits = self.0.borrow();
        let mut here = hits.iter().rev().filter(|hit| hit.area.contains(place));
        here.find_map(|hit| match &hit.target {
            Target::Nothing => Some(None),
            Target::Pane(pane) => Some(Some(pane.clone())),
            _ => None,
        })
        .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hits: &Hits, x: u16, y: u16) -> Option<Target> {
        hits.at(Position::new(x, y)).map(|hit| hit.target)
    }

    #[test]
    fn the_last_area_counts() {
        let hits = Hits::default();
        hits.add(Rect::new(0, 0, 10, 10), Target::Pane(Pane::List));
        hits.add(Rect::new(2, 2, 4, 1), Target::Cmd(Cmd::Open));
        hits.add(Rect::new(4, 0, 9, 9), Target::Nothing);

        assert_eq!(at(&hits, 2, 2), Some(Target::Cmd(Cmd::Open)));
        assert_eq!(at(&hits, 4, 2), Some(Target::Nothing));
        assert_eq!(at(&hits, 0, 9), Some(Target::Pane(Pane::List)));
        assert_eq!(at(&hits, 0, 10), None);
        assert_eq!(hits.pane_at(Position::new(2, 2)), Some(Pane::List));
        assert_eq!(hits.pane_at(Position::new(4, 2)), None);
        hits.clear();
        assert_eq!(at(&hits, 2, 2), None);
    }

    #[test]
    fn the_parts_of_a_row_end_with_it() {
        let hits = Hits::default();
        let open = || Some(Target::Cmd(Cmd::Open));
        let back = || Some(Target::Cmd(Cmd::Back));
        hits.add_row(Rect::new(5, 1, 6, 1), [(2, open()), (1, None), (9, back())]);

        let row: Vec<_> = (4..13).map(|x| at(&hits, x, 1)).collect();
        let (o, b) = (open(), back());
        assert_eq!(
            row,
            [
                None,
                o.clone(),
                o,
                None,
                b.clone(),
                b.clone(),
                b,
                None,
                None
            ]
        );
    }
}
