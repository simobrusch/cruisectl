//! The box with the stories that an AI suggests. The user picks, and only what
//! was picked is written.

use std::collections::BTreeMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use uuid::Uuid;

use super::hints::{Hint, place};
use super::keys::is_plain;
use super::questions::{AROUND, INNER, draw_box};
use super::shown::Shown;
use crate::domain::{AiIdea, AiIdeas, AiNote, BAR, JiraAccount, StoryKey};
use crate::ui::hits::{Hits, Pane, Target};
use crate::ui::screens::prompt::input::Input;
use crate::ui::text::{clean, fit, width, wrap, wrap_quoted};
use crate::ui::theme::Theme;

const WAITING: &str = "One moment, until your picks are saved...";
const CURSOR: &str = "▌";
/// Columns for the cursor and the mark of a picked one.
const BEFORE: usize = 5;

#[derive(Debug)]
pub(super) struct Ideas {
    /// Whose stories they become. They never go to another account.
    pub account: Option<JiraAccount>,
    epic: Option<StoryKey>,
    rows: Vec<Row>,
    /// The one that was rejected last, and where it stood.
    rejected: Option<(usize, Row)>,
    /// Whether a picked one goes to Jira as soon as it is written.
    creates: bool,
    remark: Option<String>,
    /// The drafts of the picked ones that are on their way to the engine. Until
    /// they are on disk, they are only here.
    sent: Vec<Uuid>,
    cursor: usize,
    /// The number of the question that is answered now.
    asking: Option<(usize, Input)>,
    shown: Shown,
}

#[derive(Debug)]
struct Row {
    /// Of its draft. The same pick never makes two.
    id: Uuid,
    idea: AiIdea,
    is_picked: bool,
    /// By the number of the question.
    answers: BTreeMap<usize, String>,
}

/// What a key did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Wish {
    Nothing,
    Close,
    /// Write these.
    Write(Vec<AiNote>),
    /// Never suggest the one under the cursor again.
    Reject,
    /// Take that back.
    Restore,
}

impl Ideas {
    /// `None` without any.
    pub fn new(account: Option<JiraAccount>, ideas: AiIdeas) -> Option<Self> {
        let row = |idea| Row {
            id: Uuid::new_v4(),
            idea,
            is_picked: false,
            answers: BTreeMap::new(),
        };
        let rows: Vec<_> = ideas.ideas.into_iter().map(row).collect();
        (!rows.is_empty()).then(|| Self {
            account,
            epic: ideas.epic,
            rows,
            rejected: None,
            creates: ideas.creates,
            remark: ideas.remark,
            sent: Vec::new(),
            cursor: 0,
            asking: None,
            shown: Shown::default(),
        })
    }

    pub fn takes_answers(&self, now: Timestamp) -> bool {
        self.shown.takes_answers(now)
    }

    fn is_sent(&self) -> bool {
        !self.sent.is_empty()
    }

    /// Whether one of these drafts was picked here and is on its way.
    pub fn has_sent(&self, ids: &[Uuid]) -> bool {
        self.sent.iter().any(|id| ids.contains(id))
    }

    pub fn send(&mut self, notes: &[AiNote]) {
        self.sent = notes.iter().map(|note| note.id).collect();
    }

    /// These are drafts now. Returns whether that was all that was picked.
    pub fn settle(&mut self, drafts: &[Uuid]) -> bool {
        let here = self.rows.get(self.cursor).map(|row| row.id);
        let sent = std::mem::take(&mut self.sent);
        let (done, open) = sent.into_iter().partition(|id| drafts.contains(id));
        let done: Vec<Uuid> = done;
        self.sent = open;
        self.rows.retain(|row| !done.contains(&row.id));
        let place = |id| self.rows.iter().position(|row| Some(row.id) == id);
        let at = place(here).or_else(|| place(self.sent.first().copied()));
        let last = self.rows.len().saturating_sub(1);
        self.cursor = at.unwrap_or(self.cursor.min(last));
        self.sent.is_empty()
    }

    /// The rest got nowhere, so the user can pick again.
    pub fn reopen(&mut self) {
        self.sent.clear();
    }

    /// Returns the title.
    pub fn reject(&mut self) -> Option<String> {
        if self.cursor >= self.rows.len() {
            return None;
        }
        let row = self.rows.remove(self.cursor);
        let title = row.idea.title.clone();
        self.rejected = Some((self.cursor, row));
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
        Some(title)
    }

    pub fn can_restore(&self) -> bool {
        self.rejected.is_some()
    }

    /// Returns the title of the one that is there again.
    pub fn restore(&mut self) -> Option<String> {
        let (at, row) = self.rejected.take()?;
        let title = row.idea.title.clone();
        self.cursor = at.min(self.rows.len());
        self.rows.insert(self.cursor, row);
        Some(title)
    }

    pub fn on_key(&mut self, event: KeyEvent, now: Timestamp) -> Wish {
        if self.asking.is_some() {
            self.on_answer(event);
            return Wish::Nothing;
        }
        let last = self.rows.len().saturating_sub(1);
        match event.code {
            KeyCode::Esc => return Wish::Close,
            KeyCode::Down => self.cursor = (self.cursor + 1).min(last),
            KeyCode::Up => self.cursor = self.cursor.saturating_sub(1),
            _ if is_plain(event, 'j') => self.cursor = (self.cursor + 1).min(last),
            _ if is_plain(event, 'k') => self.cursor = self.cursor.saturating_sub(1),
            _ if self.is_sent() => {}
            // As with every box, nothing is picked in the first moment.
            _ if !self.shown.takes_answers(now) => {}
            KeyCode::Enter if event.modifiers == KeyModifiers::NONE && !self.rows.is_empty() => {
                return Wish::Write(self.notes());
            }
            _ if is_plain(event, 'v') => self.pick(self.cursor),
            _ if is_plain(event, 'a') => self.ask(),
            _ if is_plain(event, 'x') && !self.rows.is_empty() => return Wish::Reject,
            _ if is_plain(event, 'u') && self.can_restore() => return Wish::Restore,
            _ => {}
        }
        Wish::Nothing
    }

    pub fn on_paste(&mut self, text: &str) {
        if let Some((_, input)) = &mut self.asking {
            input.insert(text);
        }
    }

    /// A click on a row.
    pub fn select(&mut self, id: &str) {
        let index = id.parse().ok().filter(|index| *index < self.rows.len());
        match index.filter(|_| self.asking.is_none() && !self.is_sent()) {
            Some(index) if index == self.cursor => self.pick(index),
            Some(index) => self.cursor = index,
            None => {}
        }
    }

    fn pick(&mut self, index: usize) {
        if let Some(row) = self.rows.get_mut(index) {
            row.is_picked = !row.is_picked;
        }
    }

    /// The first question without an answer, or else the first one again.
    fn ask(&mut self) {
        let Some(row) = self.rows.get(self.cursor) else {
            return;
        };
        let count = row.idea.questions.len();
        let open = (0..count).find(|number| !row.answers.contains_key(number));
        if let Some(number) = open.or((count > 0).then_some(0)) {
            let mut input = Input::default();
            input.set(row.answers.get(&number).cloned().unwrap_or_default());
            self.asking = Some((number, input));
        }
    }

    /// `Enter` goes on to the next question. `Esc` leaves the rest open.
    fn on_answer(&mut self, event: KeyEvent) {
        let Some((number, mut input)) = self.asking.take() else {
            return;
        };
        match event.code {
            KeyCode::Esc => return,
            KeyCode::Left => input.move_left(),
            KeyCode::Right => input.move_right(),
            KeyCode::Enter => {
                let answer = input.text().trim().to_string();
                let Some(row) = self.rows.get_mut(self.cursor) else {
                    return;
                };
                if answer.is_empty() {
                    row.answers.remove(&number);
                } else {
                    row.answers.insert(number, answer);
                }
                // With another text, it's another draft.
                row.id = Uuid::new_v4();
                let next = number + 1;
                if next < row.idea.questions.len() && !row.answers.contains_key(&next) {
                    self.asking = Some((next, Input::default()));
                }
                return;
            }
            _ => input.on_key(event),
        }
        self.asking = Some((number, input));
    }

    /// The picked ones, or the one under the cursor.
    fn notes(&self) -> Vec<AiNote> {
        let picked: Vec<&Row> = self.rows.iter().filter(|row| row.is_picked).collect();
        let rows = if picked.is_empty() {
            self.rows.get(self.cursor).into_iter().collect()
        } else {
            picked
        };
        let note = |row: &Row| AiNote {
            id: row.id,
            text: row.note(),
            epic: self.epic.clone(),
        };
        rows.into_iter().map(note).collect()
    }

    pub fn draw(&self, frame: &mut Frame, body: Rect, theme: Theme, now: Timestamp, hits: &Hits) {
        self.shown.note(now);
        let room = usize::from(body.height.saturating_sub(AROUND));
        let mut lines: Vec<Line> = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            lines.push(row.line(index == self.cursor, theme));
        }
        let rows = lines.len();
        if rows == 0 {
            lines.push(Line::raw("No suggestion is left."));
        }
        let above = lines.len();
        let foot = self.foot();
        let more = self.rows.get(self.cursor).map(|row| row.details(theme));
        let remark = self
            .remark
            .iter()
            .flat_map(|text| wrap(&clean(text), INNER));
        let remark = remark.map(|text| Line::styled(text, theme.warning()));
        let mut more: Vec<Line> = remark.chain(more.unwrap_or_default()).collect();
        let free = room.saturating_sub(above + 1 + foot.len());
        if more.len() > free {
            more.truncate(free.saturating_sub(1));
            more.push(Line::styled("...", theme.dim()));
        }
        lines.push(Line::default());
        lines.extend(more);
        lines.extend(foot.into_iter().map(Line::raw));
        let typing = self
            .asking
            .as_ref()
            .map(|(_, input)| input.visible(INNER - 1));
        let input_row = lines.len();
        lines.push(typing.map_or_else(Line::default, |(before, after)| {
            Line::raw(format!("{before}{after}"))
        }));
        let hints = self.hints();
        lines.push(hints.iter().flat_map(|hint| hint.draw(theme)).collect());
        let last = lines.len() - 1;
        let inside = draw_box(frame, body, theme, "The AI suggests", "", lines);
        hits.add(inside, Target::Pane(Pane::Dialog));
        for (index, row) in inside.rows().take(rows).enumerate() {
            hits.add(row, Target::Choice(index.to_string()));
        }
        if let Some(row) = inside.rows().nth(last) {
            place(hits, row, &hints);
        }
        if let Some(((before, _), row)) = typing.zip(inside.rows().nth(input_row)) {
            let x = row.x + u16::try_from(width(before)).unwrap_or(0);
            frame.set_cursor_position(Position::new(x, row.y));
        }
    }

    /// The question that is answered now, or what the user waits for.
    fn foot(&self) -> Vec<String> {
        if self.is_sent() {
            return vec![WAITING.into()];
        }
        let row = self.rows.get(self.cursor);
        let question = self.asking.as_ref().zip(row);
        let question = question.and_then(|((number, _), row)| row.idea.questions.get(*number));
        question.map_or_else(Vec::new, |text| wrap(&clean(text), INNER))
    }

    fn hints(&self) -> Vec<Hint> {
        let key = |c| Target::key(KeyCode::Char(c));
        let enter = |what| Hint::new("Enter", what, Target::key(KeyCode::Enter));
        let esc = |what| Hint::new("Esc", what, Target::key(KeyCode::Esc));
        if self.asking.is_some() {
            return vec![enter("Next"), esc("Leave open")];
        }
        let back = self.rejected.as_ref();
        let back = back.map(|_| Hint::new("u", "Bring it back", key('u')));
        if self.is_sent() {
            return vec![esc("Close")];
        }
        if self.rows.is_empty() {
            return back.into_iter().chain([esc("Close")]).collect();
        }
        let write = if self.creates {
            "Create"
        } else {
            "Write a draft"
        };
        let mut hints = vec![enter(write), Hint::new("v", "Pick", key('v'))];
        let row = self.rows.get(self.cursor);
        if row.is_some_and(|row| !row.idea.questions.is_empty()) {
            hints.push(Hint::new("a", "Answer", key('a')));
        }
        hints.push(Hint::new("x", "Never", key('x')));
        hints.push(esc("Close"));
        hints
    }
}

impl Row {
    fn line(&self, is_selected: bool, theme: Theme) -> Line<'static> {
        let mark = if self.is_picked { "[x] " } else { "[ ] " };
        let title = fit(&clean(&self.idea.title), INNER - BEFORE);
        if is_selected {
            let text = Span::styled(format!("{mark}{title}"), theme.selected());
            return Line::from(vec![Span::styled(CURSOR, theme.key()), text]);
        }
        Line::raw(format!(" {mark}{title}"))
    }

    fn details(&self, theme: Theme) -> Vec<Line<'static>> {
        let idea = &self.idea;
        let similar = idea
            .similar
            .iter()
            .map(|other| format!("{BAR}Similar: {other}"));
        let similar = similar.flat_map(|text| wrap_quoted(&clean(&text), INNER));
        let mut lines: Vec<Line> = similar
            .map(|text| Line::styled(text, theme.warning()))
            .collect();
        let nearest = idea.nearest.as_ref().filter(|_| idea.similar.is_none());
        let nearest = nearest.map(|key| format!("Closest story: {key}"));
        let texts = [idea.benefit.clone(), idea.gap.clone()].into_iter();
        let texts = texts.chain(nearest).filter(|text| !text.is_empty());
        for text in texts {
            lines.extend(wrap(&clean(&text), INNER).into_iter().map(Line::raw));
        }
        for (number, question) in idea.questions.iter().enumerate() {
            let text = match self.answers.get(&number) {
                Some(answer) => format!("{question} {answer}"),
                None => format!("Open: {question}"),
            };
            let rows = wrap(&clean(&text), INNER).into_iter();
            lines.extend(rows.map(|row| Line::styled(row, theme.dim())));
        }
        lines
    }

    /// What the AI gets for the whole story. The questions that nobody answered
    /// become its open points.
    fn note(&self) -> String {
        let idea = &self.idea;
        let mut lines = vec![idea.title.clone(), idea.benefit.clone(), idea.gap.clone()];
        for (number, question) in idea.questions.iter().enumerate() {
            lines.push(match self.answers.get(&number) {
                Some(answer) => format!("{question} {answer}"),
                None => format!("{question} (?)"),
            });
        }
        lines.retain(|line| !line.trim().is_empty());
        lines.join("\n")
    }
}
