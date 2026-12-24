//! A program of the engine on the screen: what it shows, and what the user does
//! with it.
//!
//! A [`Pane`] belongs to one session and knows nothing of the others, so there
//! can be several. It has two modes, as in Neovim: while typing, each key goes to
//! the program, and otherwise the keys move through its text.

pub mod cells;
mod draw;
pub mod look;
pub mod mouse;
pub mod past;
pub mod reader;
mod sending;
pub mod typing;
pub mod way_out;

use std::cell::Cell;

use jiff::Timestamp;
use uuid::Uuid;

use crate::protocol::{Input, ToEngine};
use crate::terminal::{Changes, CursorShape, Page, Size, View};
use crate::ui::Cmd;
use mouse::Pointer;
use reader::{Did, Reader};
use typing::Typing;
use way_out::WayOut;

/// How far the pane is with the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// The shell with this number is starting, so there is no ID yet.
    Starting(u64),
    /// The engine should send its view.
    ToOpen,
    /// It does, for this size.
    Open(Size),
    /// The program has ended. This is the last that it showed.
    Ended,
}

/// Whether a snapshot has named the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listed {
    /// It may not be there any more.
    NotYet,
    /// It has just started here, so one of the next will.
    Soon,
    /// It is gone when a later one doesn't.
    Yes,
}

#[derive(Debug)]
pub struct Pane {
    session: Uuid,
    pub listed: Listed,
    way: Way,
    view: View,
    /// Whether it still has to send one since the last [`ToEngine::Open`].
    awaits_view: bool,
    typing: Typing,
    /// Typed before the engine was ready for it.
    waiting: Vec<Input>,
    waiting_cost: usize,
    /// The text of one moment, while the user reads in it.
    reader: Option<Reader>,
    search: String,
    /// The room for it.
    size: Cell<Size>,
    pointer: Pointer,
    /// Whether the program knows that the user looks at it.
    has_focus: bool,
    /// What the user has to hear.
    notice: Option<&'static str>,
}

/// Something that the user wants of a pane, for the app to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Wish {
    /// To tell the user.
    Say(&'static str),
    Copy(String),
    /// To open this address, once the user has seen it.
    Link(String),
    /// To go back to the list.
    Close,
    /// The key has no use here.
    Nothing,
}

const NO_LINK: &str = "There is no link in this line.";
const NEW_SIZE: &str = "The window has another size, so this shows the newest lines again.";

impl Pane {
    pub fn new(session: Uuid, size: Size) -> Self {
        Self {
            session,
            listed: Listed::NotYet,
            way: Way::ToOpen,
            view: View::default(),
            awaits_view: false,
            typing: Typing::default(),
            waiting: Vec::new(),
            waiting_cost: 0,
            reader: None,
            search: String::new(),
            size: Cell::new(size),
            pointer: Pointer::default(),
            has_focus: false,
            notice: None,
        }
    }

    /// For a shell that the engine was asked to start. The user can type already.
    pub fn starting(ask: u64, size: Size) -> Self {
        let mut pane = Self::new(Uuid::nil(), size);
        pane.way = Way::Starting(ask);
        pane.listed = Listed::Soon;
        pane.typing.begin();
        pane
    }

    #[must_use]
    pub fn with_way_out(mut self, way_out: WayOut) -> Self {
        self.typing.set_way_out(way_out);
        self
    }

    /// The shell has its ID now. `false` if it is another one.
    pub fn has_started(&mut self, ask: u64, session: Uuid) -> bool {
        let is_it = self.way == Way::Starting(ask);
        if is_it {
            self.session = session;
            self.way = Way::ToOpen;
        }
        is_it
    }

    pub fn awaits(&self, ask: u64) -> bool {
        self.way == Way::Starting(ask)
    }

    /// `None` as long as it is starting.
    pub fn session(&self) -> Option<Uuid> {
        (!matches!(self.way, Way::Starting(_))).then_some(self.session)
    }

    pub fn is_of(&self, session: Uuid) -> bool {
        self.session() == Some(session)
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// Whether the engine has sent any view.
    pub fn has_view(&self) -> bool {
        !self.view.rows.is_empty()
    }

    /// Whether the engine hasn't shown yet that it could open this.
    pub fn awaits_view(&self) -> bool {
        self.awaits_view
    }

    pub fn take_notice(&mut self) -> Option<&'static str> {
        self.notice.take()
    }

    pub fn has_ended(&self) -> bool {
        self.way == Way::Ended
    }

    /// Whether keys go to the program.
    pub fn is_typing(&self) -> bool {
        self.typing.is_on()
    }

    /// Whether `Ctrl+\` waits for the next key.
    pub fn is_holding(&self) -> bool {
        self.typing.is_holding()
    }

    /// Whether it shows an older moment.
    pub fn is_reading(&self) -> bool {
        self.reader.is_some()
    }

    /// How many newer lines are out of view, while it shows an older moment.
    pub fn below(&self) -> Option<usize> {
        self.reader.as_ref().map(Reader::below)
    }

    /// The room that it has from now on. What to do about it follows with the
    /// next tick.
    pub fn fit(&self, size: Size) {
        self.size.set(size);
    }

    /// Nobody can see it any more. What it showed last stays, until the engine
    /// is asked again. Returns whether it still sends its views.
    pub fn hide(&mut self) -> bool {
        // It was asked for all that has a view, also if that is the last one.
        let is_open = matches!(self.way, Way::Open(_));
        self.on_lost();
        is_open
    }

    /// What to tell the engine, best before and after each frame. `has_focus` is
    /// whether the user looks at this window.
    pub fn on_tick(&mut self, has_focus: bool, now: Timestamp) -> Vec<ToEngine> {
        let session = self.session;
        let size = self.size.get();
        let mut told = Vec::new();
        match self.way {
            Way::Starting(_) | Way::Ended => return told,
            Way::ToOpen => {
                self.way = Way::Open(size);
                self.awaits_view = true;
                told.push(ToEngine::Open { session, size });
                self.waiting_cost = 0;
                let waiting = std::mem::take(&mut self.waiting).into_iter();
                told.extend(waiting.map(|input| ToEngine::Input { session, input }));
            }
            Way::Open(known) if known != size => {
                self.way = Way::Open(size);
                self.leave_past();
                told.push(ToEngine::Resize { session, size });
            }
            Way::Open(_) => {}
        }
        let looks = has_focus && self.is_typing();
        if self.has_focus != looks {
            self.has_focus = looks;
            let input = Input::Focus(looks);
            told.push(ToEngine::Input { session, input });
        }
        let reader = self.reader.as_mut().filter(|reader| reader.wants_more());
        if let Some((before, count)) = reader.and_then(|reader| reader.past().ask(now)) {
            told.push(ToEngine::History {
                session,
                before,
                count,
            });
        }
        told
    }

    /// The connection is gone. What is there stays, until the engine can be asked
    /// again.
    pub fn on_lost(&mut self) {
        if matches!(self.way, Way::Open(_)) {
            self.way = Way::ToOpen;
        }
        self.has_focus = false;
        if let Some(reader) = &mut self.reader {
            reader.past().forget_question();
        }
    }

    pub fn on_view(&mut self, whole: bool, changes: Changes) {
        let (had_view, columns) = (self.has_view(), self.view.size.columns);
        if whole {
            self.view = View::default();
        }
        changes.apply(&mut self.view);
        if had_view && self.view.size.columns != columns {
            self.leave_past();
        }
        self.awaits_view = false;
        // The refusal was about something else.
        if self.way == Way::Ended {
            self.way = Way::Open(self.view.size);
        }
    }

    /// With another width, all lines are others.
    fn leave_past(&mut self) {
        self.pointer.stop();
        if self.is_reading() {
            self.resume();
            self.notice = Some(NEW_SIZE);
        }
    }

    pub fn on_end(&mut self) {
        self.way = Way::Ended;
        self.waiting.clear();
    }

    /// Lines above the screen. Returns what to tell the user.
    pub fn on_history(&mut self, before: u64, page: Page) -> Option<&'static str> {
        let reader = self.reader.as_mut()?;
        reader.take(before, page, &self.search)
    }

    /// Shows what the program shows now.
    fn resume(&mut self) {
        self.reader = None;
        self.pointer.forget_part();
        self.search.clear();
    }

    fn reader(&mut self) -> &mut Reader {
        if self.reader.is_none() {
            // The button went down on another text than this one.
            self.pointer.stop();
            self.pointer.forget_part();
        }
        self.reader.get_or_insert_with(|| Reader::new(&self.view))
    }

    /// A command in navigation mode. What it needs of the engine follows with the
    /// next tick. Only what moves keeps the text of this moment.
    pub fn on_cmd(&mut self, cmd: Cmd) -> Wish {
        if cmd == Cmd::Back {
            return self.go_back();
        }
        let was_reading = self.is_reading();
        let (wish, stays) = self.read(cmd);
        if !(was_reading || stays) {
            self.resume();
        }
        wish
    }

    /// Whether the text should stand still from now on comes with the wish.
    fn read(&mut self, cmd: Cmd) -> (Wish, bool) {
        let search = self.search.clone();
        let reader = self.reader();
        match cmd {
            Cmd::Copy => {
                let text = reader.copied();
                reader.clear_selection();
                return (Wish::Copy(text), false);
            }
            Cmd::Browser => {
                let cursor = reader.cursor();
                let link = reader.link_at(cursor).or(reader.link_in(cursor.line));
                let wish = link.map_or(Wish::Say(NO_LINK), |link| Wish::Link(link.into()));
                return (wish, false);
            }
            _ => {}
        }
        match reader.on_cmd(cmd, &search) {
            Did::Moved => (Wish::Say(""), true),
            Did::Said(text) => (Wish::Say(text), false),
            Did::Left => {
                self.resume();
                (Wish::Say(""), false)
            }
            Did::Nothing => (Wish::Nothing, false),
        }
    }

    /// One step: from the selection, the search, the past, and then the program.
    fn go_back(&mut self) -> Wish {
        match &mut self.reader {
            Some(reader) if reader.has_selection() => reader.clear_selection(),
            Some(_) if !self.search.is_empty() => self.search.clear(),
            Some(_) => self.resume(),
            None => return Wish::Close,
        }
        Wish::Say("")
    }

    /// With every character typed after `/`. An empty text ends the search.
    pub fn set_search(&mut self, text: &str) {
        self.search = text.into();
        self.reader().look_for(text);
    }

    /// The text of the search is final.
    pub fn keep_search(&mut self) {
        self.reader().keep_search();
    }

    /// The shape of the cursor and whether it blinks, if the program has it now.
    pub fn cursor_shape(&self) -> Option<(CursorShape, bool)> {
        let cursor = self.view.cursor;
        let is_there = self.is_typing() && self.reader.is_none() && cursor.visible;
        is_there.then_some((cursor.shape, cursor.blinks))
    }
}

#[cfg(test)]
mod tests;
