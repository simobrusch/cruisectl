//! Questions that need a yes or a no.

use std::cell::{Cell, OnceCell};

use crossterm::event::KeyCode;
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Padding, Paragraph};
use unicode_width::UnicodeWidthStr;
use uuid::Uuid;

use super::deeds::Asked;
use super::dialogs::{SKIP, STILL_FIRST};
use super::hints::{Hint, place};
use super::new_story::Yes;
use super::pasted::Texts;
use super::posts::PostYes;
use super::shown::Shown;
use super::sprints;
use crate::domain::work::{UserWish, WorkId, WorkRequest};
use crate::domain::{Action, Doubt, Errand, Person, PostRequest};
use crate::ui::hits::{Hits, Pane, Target};
use crate::ui::text::{clean, wrap_quoted};
use crate::ui::theme::Theme;

const NO_TEXT: &str = "This needs your OK. Go ahead?";
const WIDTH: u16 = 60;
/// Columns for the border and the padding.
const SIDES: u16 = 4;
/// Columns for text.
pub(super) const INNER: usize = (WIDTH - SIDES) as usize;
/// Rows for the border, a blank line and the answers.
pub(in crate::ui) const AROUND: u16 = 4;

/// What a yes leads to.
#[derive(Debug, Clone)]
pub(super) enum Answer {
    /// Send this action again, confirmed.
    Act(u64, Action),
    /// Move the story after its pull request was merged. The engine may still ask.
    Move(Box<Action>),
    /// The same for something on GitHub.
    Deed(Box<Asked>),
    /// This many working agents stop with the engine, as the question says.
    Shutdown(Running),
    Restart(Running),
    /// About the new story that is open.
    Story(Yes),
    /// About the comment that is open.
    Post(PostYes),
    Sprint(sprints::Yes),
    /// Give this text to the programs that the question names.
    Paste(Texts),
    /// Let this session copy, from now on without a question. The text is the
    /// first one.
    Copy(Uuid, String),
    /// Open this address in the browser.
    Link(String),
    Stop(Uuid),
    /// Close the program, though a text is on its way.
    Quit,
    /// Go on with this login on GitHub, and send this.
    OtherLogin(Box<(Person, Errand)>),
    /// Forget the text of the open form for GitHub, and close it.
    DropText,
    /// The same for an answer to an agent, which nobody keeps.
    DropWords,
    /// Tell this to a work of an agent.
    Tell(Box<WorkRequest>),
    /// This is on GitHub. A no says that it isn't.
    Seen(Box<Doubt>),
}

/// A text that the engine keeps until the user has closed the question that shows it,
/// by its ID.
#[derive(Debug, Clone, Copy)]
pub(super) enum ToShow {
    /// What a change of a story has replaced.
    Replaced(Uuid),
    /// That others may see a comment than the user was told.
    Readers(Uuid),
}

#[derive(Debug)]
pub(super) struct Question {
    /// Each paragraph starts on its own line.
    paragraphs: Vec<String>,
    /// The text in rows that fit into the box, kept from the first frame on: with
    /// 57 KB, a frame takes 3.6 ms instead of 21.7 ms in a debug build.
    rows: OnceCell<Vec<String>>,
    pub yes: Answer,
    /// What to tell the user after a no.
    pub after_no: Option<&'static str>,
    /// What only this question shows.
    pub notice: Option<ToShow>,
    /// Whether a yes has to wait until the end of the text was on the screen.
    needs_reading: bool,
    /// The first visible row of the text.
    offset: usize,
    /// The last possible offset, or `None` before the first drawing.
    last_offset: Cell<Option<usize>>,
    /// Whether the end of the text was drawn.
    read: Cell<bool>,
    shown: Shown,
}

impl Question {
    pub fn new(paragraphs: Vec<String>, yes: Answer) -> Self {
        Self {
            paragraphs,
            rows: OnceCell::new(),
            yes,
            after_no: None,
            notice: None,
            needs_reading: true,
            offset: 0,
            last_offset: Cell::new(None),
            read: Cell::new(false),
            shown: Shown::default(),
        }
    }

    /// The same question in other words.
    pub fn say(&mut self, paragraphs: Vec<String>) {
        if self.paragraphs != paragraphs {
            self.paragraphs = paragraphs;
            self.rows = OnceCell::new();
        }
    }

    pub fn needs_reading(self, needs_reading: bool) -> Self {
        Self {
            needs_reading,
            ..self
        }
    }

    pub fn after_no(self, text: &'static str) -> Self {
        Self {
            after_no: Some(text),
            ..self
        }
    }

    pub fn action(text: &str, id: u64, action: Action) -> Self {
        let paragraphs: Vec<_> = text.trim().lines().map(clean).collect();
        let blank = paragraphs.iter().all(|line| line.trim().is_empty());
        let paragraphs = if blank {
            vec![NO_TEXT.into()]
        } else {
            paragraphs
        };
        let is_undo = matches!(action, Action::Undo { .. });
        Self {
            after_no: is_undo.then_some(STILL_FIRST),
            ..Self::new(paragraphs, Answer::Act(id, action))
        }
    }

    pub fn quit() -> Self {
        let text = "Your text is still on its way. Quit anyway?";
        Self::new(vec![text.into()], Answer::Quit)
    }

    /// About the new story that is open.
    pub fn story(text: &str, yes: Yes) -> Self {
        let paragraphs = text.lines().map(clean).collect();
        Self::new(paragraphs, Answer::Story(yes))
    }

    pub fn with_notice(self, notice: ToShow) -> Self {
        Self {
            notice: Some(notice),
            ..self
        }
    }

    /// About a sprint, with a paragraph for each text.
    pub fn sprint(text: &[String], yes: sprints::Yes) -> Self {
        let paragraphs = text.iter().map(|text| clean(text)).collect();
        Self::new(paragraphs, Answer::Sprint(yes))
    }

    /// `works` is what happens to the stories that agents do by themselves.
    pub fn shutdown(running: Running, works: Option<String>) -> Self {
        let mut paragraphs = running.will_end();
        paragraphs.extend(works.map(|works| clean(&works)));
        paragraphs.push("Stop the engine?".into());
        Self::new(paragraphs, Answer::Shutdown(running))
    }

    /// For an engine of another version, or with another protocol.
    pub fn restart(engine: &str, running: Running) -> Self {
        let mine = env!("CARGO_PKG_VERSION");
        let difference = if engine == mine {
            format!("The engine is another build of {mine}.")
        } else {
            let engine = clean(engine);
            format!("The engine is version {engine}, but this is {mine}.")
        };
        let mut paragraphs = vec![difference];
        paragraphs.extend(running.will_end());
        paragraphs.push("Restart it?".into());
        Self {
            after_no: Some("Kept the engine. To restart it later, stop it with :shutdown."),
            ..Self::new(paragraphs, Answer::Restart(running))
        }
    }

    /// The story that stays after a no.
    pub fn kept_story(&self) -> Option<Uuid> {
        match self.yes {
            Answer::Story(Yes::TakeBack(id)) => Some(id),
            _ => None,
        }
    }

    /// The comment that stays after a no.
    pub fn kept_post(&self) -> Option<Uuid> {
        match &self.yes {
            Answer::Post(PostYes::Drop(request)) => match **request {
                PostRequest::Drop { id, .. } => Some(id),
                _ => None,
            },
            _ => None,
        }
    }

    /// The work that a yes takes off the lists.
    pub fn forgets(&self) -> Option<WorkId> {
        match self.tells()? {
            WorkRequest::Tell {
                work,
                what: UserWish::Forget { .. },
                ..
            } => Some(*work),
            _ => None,
        }
    }

    fn tells(&self) -> Option<&WorkRequest> {
        match &self.yes {
            Answer::Tell(request) => Some(request),
            _ => None,
        }
    }

    /// Whether it asks a work for the same in the same words.
    pub fn is_same(&self, other: &Self) -> bool {
        self.paragraphs == other.paragraphs && self.tells() == other.tells()
    }

    /// As if it was never shown.
    pub fn again(self) -> Self {
        Self {
            after_no: self.after_no,
            notice: self.notice,
            needs_reading: self.needs_reading,
            ..Self::new(self.paragraphs, self.yes)
        }
    }

    pub fn was_drawn(&self) -> bool {
        self.shown.was_drawn()
    }

    pub fn takes_answers(&self, now: Timestamp) -> bool {
        self.shown.takes_answers(now)
    }

    pub fn takes_yes(&self, now: Timestamp) -> bool {
        self.was_read() && self.takes_answers(now)
    }

    /// After any answer to a question with a notice, the engine forgets that text
    /// for good. So a no has to wait there like a yes.
    pub fn takes_no(&self, now: Timestamp) -> bool {
        self.notice.is_none() || self.takes_yes(now)
    }

    /// The number of the undo that it is about.
    pub fn undo(&self) -> Option<u64> {
        match self.yes {
            Answer::Act(id, Action::Undo { .. }) => Some(id),
            _ => None,
        }
    }

    pub fn was_read(&self) -> bool {
        self.read.get() || !self.needs_reading
    }

    pub fn scroll_down(&mut self) {
        let last = self.last_offset.get().unwrap_or(0);
        self.offset = (self.offset + 1).min(last);
    }

    pub fn scroll_up(&mut self) {
        // The window may have grown since the last key.
        let last = self.last_offset.get().unwrap_or(0);
        self.offset = self.offset.min(last).saturating_sub(1);
    }

    /// Draws a box in the middle of `body`. `waiting` more questions follow.
    pub fn draw(
        &self,
        frame: &mut Frame,
        body: Rect,
        theme: Theme,
        now: Timestamp,
        waiting: usize,
        hits: &Hits,
    ) {
        self.shown.note(now);
        let rows = self.rows.get_or_init(|| self.wrapped());
        let room = body.height - AROUND;
        let shown_rows = u16::try_from(rows.len()).map_or(room, |rows| rows.min(room));
        let visible = usize::from(shown_rows);
        let last = rows.len() - visible;
        let offset = self.offset.min(last);
        self.last_offset.set(Some(last));
        if offset == last {
            self.read.set(true);
        }
        let shown = rows[offset..offset + visible].iter();
        let mut lines: Vec<Line> = shown.map(|row| Line::raw(row.as_str())).collect();
        lines.push(Line::default());
        let answers = self.answers(last > 0);
        lines.push(answers.iter().flat_map(|hint| hint.draw(theme)).collect());
        let row = lines.len() - 1;

        let title = match waiting {
            0 => "Please confirm".to_string(),
            more => format!("Please confirm ({more} more)"),
        };
        let inside = draw_box(frame, body, theme, &title, "", lines);
        hits.add(inside, Target::Pane(Pane::Dialog));
        if let Some(row) = inside.rows().nth(row) {
            place(hits, row, &answers);
        }
    }

    /// With the blank lines.
    fn wrapped(&self) -> Vec<String> {
        let rows = self.paragraphs.iter().flat_map(|paragraph| {
            let rows = wrap_quoted(paragraph, INNER);
            if rows.is_empty() {
                vec![String::new()]
            } else {
                rows
            }
        });
        rows.collect()
    }

    /// The keys that work now.
    fn answers(&self, scrolls: bool) -> Vec<Hint> {
        let is_seen = matches!(self.yes, Answer::Seen(_));
        let (yes, no) = if is_seen {
            ("It is there", "It isn't there")
        } else {
            ("Yes", "No")
        };
        let hints = [
            (self.was_read(), 'y', yes),
            (self.notice.is_none() || self.was_read(), 'n', no),
            (self.undo().is_some(), SKIP, "Skip"),
            (scrolls, 'j', "Read on"),
            (scrolls, 'k', "Back up"),
        ];
        let shown = hints.into_iter().filter(|(works, ..)| *works);
        let hint = |(_, key, what)| {
            let target = Target::key(KeyCode::Char(key));
            Hint::new(key, what, target)
        };
        let later = Hint::new("Esc", "Not now", Target::key(KeyCode::Esc));
        shown.map(hint).chain(is_seen.then_some(later)).collect()
    }
}

/// A box in the middle of `body`, with `foot` in its lower border. Returns the
/// area of the lines.
pub(in crate::ui) fn draw_box(
    frame: &mut Frame,
    body: Rect,
    theme: Theme,
    title: &str,
    foot: &str,
    lines: Vec<Line>,
) -> Rect {
    let rows = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
    let height = Constraint::Length(body.height.min(rows));
    let area = body.centered(Constraint::Length(WIDTH), height);
    let mut block = Block::bordered()
        .title(Span::styled(format!(" {title} "), theme.title()))
        .border_style(theme.warning())
        .padding(Padding::horizontal(1));
    if !foot.is_empty() {
        block = block.title_bottom(Line::raw(format!(" {foot} ")).right_aligned());
    }
    let inside = block.inner(area);
    clear_half_characters(frame.buffer_mut(), area);
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
    inside
}

/// What ends with the engine.
#[derive(Debug, Clone)]
pub(super) enum Running {
    /// All that an engine tells before its first snapshot.
    Count(usize),
    Names(Vec<String>),
}

impl Running {
    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }

    fn count(&self) -> usize {
        match self {
            Self::Count(count) => *count,
            Self::Names(names) => names.len(),
        }
    }

    /// Whether something runs that is not among the others.
    pub fn has_more_than(&self, others: &Self) -> bool {
        let is_new = match (self, others) {
            (Self::Names(names), Self::Names(others)) => names.iter().any(|x| !others.contains(x)),
            _ => false,
        };
        is_new || self.count() > others.count()
    }

    fn will_end(&self) -> Vec<String> {
        let names = match self {
            Self::Count(_) => String::new(),
            Self::Names(names) => format!(": {}", clean(&names.join(", "))),
        };
        match self.count() {
            0 => Vec::new(),
            1 => vec![format!("1 session is running and will end{names}.")],
            many => vec![format!("{many} sessions are running and will end{names}.")],
        }
    }
}

/// Removes wide characters that would reach into the area from the left.
fn clear_half_characters(buffer: &mut Buffer, area: Rect) {
    let Some(x) = area.x.checked_sub(1) else {
        return;
    };
    for y in area.top()..area.bottom() {
        if let Some(cell) = buffer.cell_mut((x, y)).filter(|c| c.symbol().width() > 1) {
            cell.set_symbol(" ");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_never_covers_half_a_character() {
        let mut buffer = Buffer::with_lines(["a日本b"]);

        // The box starts in the middle of the first wide character.
        clear_half_characters(&mut buffer, Rect::new(2, 0, 3, 1));

        assert_eq!(buffer[(0, 0)].symbol(), "a");
        assert_eq!(buffer[(1, 0)].symbol(), " ");
        assert_eq!(buffer[(3, 0)].symbol(), "本");
    }
}
