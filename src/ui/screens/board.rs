//! The active sprint on the columns of the board, or all its stories if it has
//! no sprints.

mod card;
mod columns;
mod cursor;
mod dragging;
mod draw;
mod facts;
mod filter;
mod status;
mod window;

use std::cell::RefCell;

use ratatui::Frame;
use ratatui::layout::Rect;

use super::dragging::{Drags, Held};
use super::words::{before_jira, denied, not_connected, notice};
use super::{Screen, View};
use crate::domain::{Action, ItemRef, Right, Snapshot, StoryKey};
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::hits::{Pane, Spot};
use crate::ui::text::{clean, fit};
use columns::Board;
use cursor::Cursor;
use draw::{Painter, Scroll};
use facts::Facts;

pub(super) fn screen() -> Box<dyn Screen> {
    Box::new(BoardScreen::default())
}

#[derive(Default)]
struct BoardScreen {
    /// Drawing settles it too, so that it knows where its card was last seen.
    cursor: RefCell<Cursor>,
    filter: String,
    /// The cursor from before the filter, until it or a card is moved.
    unfiltered: Option<Cursor>,
    scroll: Scroll,
    /// The card that the mouse holds.
    held: RefCell<Option<Held>>,
    notice: Option<String>,
}

impl Screen for BoardScreen {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let board = Board::new(view.snapshot, &self.filter);
        if let Some(text) = self.instead_of(&board, view.snapshot) {
            frame.render_widget(fit(&text, usize::from(area.width)), area);
            return;
        }
        let cursor = self.cursor.borrow().settled(&board);
        let painter = Painter {
            view,
            board: &board,
            cursor: &cursor,
            filter: &self.filter,
            scroll: &self.scroll,
            facts: Facts::new(view.snapshot, view.work),
            rules: RefCell::default(),
        };
        painter.draw(frame, area);
        self.mark_target(frame, view, &board, painter.rules);
        let cursor = match self.scroll.take_dragged() {
            Some(row) => cursor.in_row(&board, row),
            None => cursor,
        };
        self.cursor.replace(cursor);
    }

    fn on_cmd(&mut self, cmd: Cmd, snapshot: &Snapshot) -> Vec<Effect> {
        let board = Board::new(snapshot, &self.filter);
        let cursor = self.cursor.borrow().settled(&board);
        let refused = refused(snapshot, &cursor);
        let action = self.plan(cmd, snapshot);
        if action.is_some() {
            self.unfiltered = None;
        }
        match cmd {
            Cmd::Back => self.set_filter(""),
            Cmd::CardLeft | Cmd::CardRight if action.is_some() => {}
            Cmd::CardLeft | Cmd::CardRight => {
                self.notice = refused.or_else(|| Some(stuck(cmd, &cursor).into()));
            }
            _ => {
                let half_page = self.scroll.half_page();
                let is_filtered = !self.filter.is_empty();
                let moved = cursor
                    .moved(cmd, &board, half_page)
                    .or_else(|| is_filtered.then(|| cursor.to_match(cmd, &board)).flatten());
                let is_hidden = self.instead_of(&board, snapshot).is_some();
                match moved {
                    // What cannot be seen does not move.
                    Some(_) if is_hidden => {}
                    Some(moved) => {
                        self.cursor.replace(moved);
                        self.unfiltered = None;
                    }
                    None => self.notice = notice(cmd, is_filtered),
                }
            }
        }
        action.map(Effect::act).into_iter().collect()
    }

    fn plan(&self, cmd: Cmd, snapshot: &Snapshot) -> Option<Action> {
        let board = Board::new(snapshot, &self.filter);
        let cursor = self.cursor.borrow().settled(&board);
        let to = match cmd {
            _ if cursor.story.is_none() || refused(snapshot, &cursor).is_some() => None,
            Cmd::CardLeft => board.before(cursor.column),
            Cmd::CardRight => board.after(cursor.column),
            _ => None,
        };
        move_card(&board, cursor.story.as_ref(), to)
    }

    fn available(&self, snapshot: &Snapshot) -> Vec<Cmd> {
        let plans = |cmd| self.plan(cmd, snapshot).is_some();
        [
            (Cmd::CardRight, plans(Cmd::CardRight)),
            (Cmd::Filter, true),
            (Cmd::CardLeft, plans(Cmd::CardLeft)),
            (Cmd::Back, !self.filter.is_empty()),
            (Cmd::NewStory, true),
            (Cmd::Edit, self.current(snapshot).is_some()),
            (Cmd::Sprints, snapshot.can_change_sprints()),
        ]
        .into_iter()
        .filter_map(|(cmd, works)| works.then_some(cmd))
        .collect()
    }

    fn select(&mut self, spot: &Spot, snapshot: &Snapshot) -> bool {
        let board = Board::new(snapshot, &self.filter);
        let cursor = self.cursor.borrow().settled(&board);
        let selected = match spot {
            Spot::Item(ItemRef::Story(key)) => cursor.on(&board, key),
            Spot::Column(id) => board.find(id).map(|index| cursor.in_column(&board, index)),
            _ => None,
        };
        let Some(selected) = selected else {
            return false;
        };
        self.cursor.replace(selected);
        self.unfiltered = None;
        true
    }

    /// Cards have several lines, so it goes by one card.
    fn wheel(&mut self, pane: &Pane, lines: isize, snapshot: &Snapshot) {
        let board = Board::new(snapshot, &self.filter);
        let cursor = self.cursor.borrow().settled(&board);
        if let Pane::Column(id) = pane
            && let Some(index) = board.find(id)
        {
            self.scroll
                .turn_wheel(index, lines.signum(), index == cursor.column);
        }
    }

    /// Finds the first match on the way, and returns to the card from before
    /// when the filter is cleared.
    fn set_filter(&mut self, filter: &str) {
        let current = self.cursor.borrow().clone();
        let start = self.unfiltered.take().unwrap_or(current);
        self.filter = clean(filter).trim().to_string();
        self.unfiltered = (!self.filter.is_empty()).then(|| start.clone());
        self.cursor.replace(start.seeking(!self.filter.is_empty()));
    }

    fn current(&self, snapshot: &Snapshot) -> Option<ItemRef> {
        let board = Board::new(snapshot, &self.filter);
        let cursor = self.cursor.borrow().settled(&board);
        cursor.story.map(ItemRef::Story)
    }

    fn drags(&self) -> Option<&dyn Drags> {
        Some(self)
    }

    fn says_not_connected(&self, s: &Snapshot) -> bool {
        has_nothing(s) && not_connected(s, "Jira").is_some()
    }

    fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }
}

impl BoardScreen {
    /// What to say if there is no board to draw.
    fn instead_of(&self, board: &Board, s: &Snapshot) -> Option<String> {
        if has_nothing(s) {
            let why = not_connected(s, "Jira").or_else(|| before_jira(s).map(String::from));
            if why.is_some() {
                return why;
            }
        }
        if s.board.has_sprints() && !s.sprints.iter().any(|sprint| sprint.active) {
            return Some(
                "No active sprint. Start one with :sprint start, or open :backlog.".into(),
            );
        }
        if board.columns.is_empty() {
            return Some("This board has no columns.".into());
        }
        let nothing = !self.filter.is_empty() && board.has_no_cards();
        nothing.then(|| format!("Nothing matches \"{}\".", self.filter))
    }
}

fn has_nothing(s: &Snapshot) -> bool {
    s.sprints.is_empty() && s.stories.is_empty()
}

/// Why Jira would not let the card move.
fn refused(s: &Snapshot, cursor: &Cursor) -> Option<String> {
    denied(s, Right::Move, cursor.story.as_slice())
}

/// Why the card does not move.
fn stuck(cmd: Cmd, cursor: &Cursor) -> &'static str {
    match cmd {
        _ if cursor.story.is_none() => "There is no card here.",
        Cmd::CardLeft => "There is no column to the left.",
        _ => "There is no column to the right.",
    }
}

fn move_card(board: &Board, story: Option<&StoryKey>, to: Option<usize>) -> Option<Action> {
    let to = board.columns.get(to?)?.target?;
    Some(Action::move_story(story?.clone(), to.clone()))
}

#[cfg(test)]
mod tests;
