//! Draws the frame, the open screen and what lies on top of it.

use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};

use super::dialogs::Dialog;
use super::pane_frame::HELD;
use super::{App, Engine, Note, header};
use crate::domain::{BoardKind, ItemRef, work_list};
use crate::ui::hits::Target;
use crate::ui::key::display;
use crate::ui::pane::Pane;
use crate::ui::screens::detail::Tab;
use crate::ui::screens::{AGENTS, GITHUB, is_about_connection, misses};
use crate::ui::screens::{Page, View};
use crate::ui::text::{clean, fit, width, wrap};
use crate::ui::{Cmd, ScreenId};

const MIN_WIDTH: u16 = 80;
const MIN_HEIGHT: u16 = 24;
/// The command that closes the UI.
const QUIT: &str = ":q";
/// Between a message and what it offers.
const GAP: &str = "   ";
const TOO_SMALL: &str = "Please make the window at least 80x24.";

/// What the message line says.
struct Message {
    text: String,
    /// How many of its kind wait behind it.
    more: usize,
    style: Style,
    /// What a click on it does.
    offer: Option<Target>,
    offers_agent: bool,
    /// Whether it takes more rows if one is too short for it.
    may_grow: bool,
    /// A name in the text that gives way if one row is too short.
    name: Option<String>,
}

/// The last rows of the window.
struct Bottom {
    /// Always at least one.
    rows: Vec<String>,
    style: Style,
    /// What a click on the text does.
    offer: Option<Target>,
    /// Behind the text, each with what a click on it does.
    offers: Vec<(Vec<Span<'static>>, Option<Target>)>,
    /// The keys so far, on the right.
    pending: String,
}

impl Message {
    fn new(text: String, style: Style) -> Self {
        Self {
            text,
            more: 0,
            style,
            offer: None,
            offers_agent: false,
            may_grow: true,
            name: None,
        }
    }
}

fn taken(spans: &[Span]) -> usize {
    spans.iter().map(Span::width).sum()
}

/// Behind something else.
fn with_gap(spans: &[Span]) -> usize {
    if spans.is_empty() {
        0
    } else {
        taken(spans) + GAP.len()
    }
}

/// These rows with the padding beside them.
fn across(rows: Rect) -> Rect {
    rows.outer(Margin::new(1, 0))
}

/// The text with a shorter `name`, if it doesn't fit otherwise. Whose text it is
/// matters too, so it keeps two fifths of the room.
fn with_short_name(text: &str, name: &str, room: usize) -> String {
    let rest = width(text).saturating_sub(width(name));
    let limit = room.saturating_sub(rest).max(room * 2 / 5);
    text.replacen(name, &fit(name, limit), 1)
}

/// The text in rows of `columns`, with `more` at its end. The last row has only
/// `room` for it. If it takes more than `most` rows, it is cut, and the last one
/// stays free if it has too little room to say so.
fn in_rows(text: &str, more: &str, columns: usize, room: usize, most: usize) -> Vec<String> {
    let cut = |text: &str, room: usize| fit(text, room.saturating_sub(width(more))) + more;
    if most <= 1 || width(text) + width(more) <= room {
        return vec![cut(text, room)];
    }
    let mut rows = wrap(&format!("{text}{more}"), columns);
    if rows.last().is_none_or(|last| width(last) > room) {
        rows.push(String::new());
    }
    if rows.len() > most {
        let is_free = room < columns / 2;
        rows.truncate(most - usize::from(is_free));
        let last = rows.pop().unwrap_or_default();
        rows.push(cut(
            &format!("{last} …"),
            if is_free { columns } else { room },
        ));
        rows.extend(is_free.then(String::new));
    }
    rows
}

impl App {
    pub fn draw(&self, frame: &mut Frame, now: Timestamp) {
        self.keep_last_frame();
        self.drawn_at.set(now);
        let window = frame.area();
        let too_small = window.width < MIN_WIDTH || window.height < MIN_HEIGHT;
        self.too_small.set(too_small);
        self.covered.set(Rect::ZERO);
        self.fell_back.set(self.fell_back.get() && too_small);
        if too_small {
            self.draw_too_small(frame, window);
            return;
        }
        let rows = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
        ]);
        let [top, tabs, hints, rule, body, bottom] = rows.areas(window);
        // The names of the screens bring their own padding.
        let [top, hints, body, bottom] =
            [top, hints, body, bottom].map(|area| area.inner(Margin::new(1, 0)));
        let work = self.snapshot.as_ref().map(work_list);
        let numbers = self.names.numbers();
        let view = self.snapshot.as_ref().zip(work.as_ref());
        let view = view.map(|(snapshot, work)| View {
            snapshot,
            work,
            looks: &self.looks,
            numbers: &numbers,
            now,
            time_zone: &self.time_zone,
            theme: self.theme,
            hits: &self.hits,
        });
        self.draw_header(frame, top, tabs, view.as_ref());
        // What a drop would do is only known once the rest is drawn.
        let is_dragging = self.is_dragging_story() || self.is_dragging();
        let columns = usize::from(bottom.width);
        // Asking for it counts as showing it.
        let is_told = !is_dragging && self.prompt.is_none();
        let message = is_told.then(|| self.message()).flatten();
        let words = self.bottom(message, columns, usize::from(window.height / 2));
        let extra = u16::try_from(words.rows.len() - 1).unwrap_or(0);
        let bottom = Rect {
            y: bottom.y - extra,
            height: bottom.height + extra,
            ..bottom
        };
        if extra > 0 {
            self.covered.set(across(bottom));
        }
        let wide = Rect {
            height: rule.height + body.height,
            ..rule
        };
        let body = Rect {
            height: body.height - extra,
            ..body
        };
        if self.has_panes_in_view() {
            // Their programs would draw everything anew in another size.
            self.draw_panes(frame, wide, view.as_ref());
        } else {
            let line = "─".repeat(usize::from(rule.width));
            frame.render_widget(Line::styled(line, self.theme.dim()), rule);
            self.draw_body(frame, body, view.as_ref());
        }
        // A screen may offer other keys in a window of another size.
        self.draw_hints(frame, hints);
        let words = if is_dragging {
            let message = self.prompt.is_none().then(|| self.message());
            self.bottom(message.flatten(), columns, 1)
        } else {
            words
        };
        self.draw_bottom(frame, bottom, words);
        if let Some(dialog) = self.dialog().filter(|_| self.prompt.is_none()) {
            let behind = self.dialogs.iter().skip(1);
            let waiting = behind.filter(|dialog| !dialog.is_sprint_form()).count();
            // Only its own keys work, so nothing else can be clicked either.
            self.hits.add(window, Target::Nothing);
            match (dialog, view.as_ref()) {
                (Dialog::Form(form), Some(view)) => form.draw(frame, body, view),
                _ => dialog.draw(frame, body, self.theme, now, waiting, &self.hits),
            }
        }
        self.remember_frame();
    }

    /// The sprint with the counters, and the names of the screens with the age
    /// of the data.
    fn draw_header(&self, frame: &mut Frame, top: Rect, tabs: Rect, view: Option<&View>) {
        self.draw_tabs(frame, tabs);
        let Some(view) = view else {
            return;
        };
        let (left, right) = header::sprint_and_counters(view, top.width);
        frame.render_widget(left, top);
        frame.render_widget(right.right_aligned(), top);
        // A styled line would dim the names of the screens as well.
        // There is no room for both in a small window.
        let work = self.ai_at_work().map(String::from);
        let age = work.unwrap_or_else(|| header::age(view));
        let age = Line::from(Span::styled(age, self.theme.dim()));
        frame.render_widget(age.right_aligned(), tabs.inner(Margin::new(1, 0)));
    }

    fn draw_too_small(&self, frame: &mut Frame, window: Rect) {
        let hint = Paragraph::new(TOO_SMALL).wrap(Wrap { trim: true });
        frame.render_widget(hint, window);
        let Some(last_row) = window.rows().next_back() else {
            return;
        };
        let note = self.note.map(|note| self.note_text(note));
        if let Some(prompt) = &self.unseen.prompt {
            frame.render_widget(Clear, last_row);
            prompt.draw(frame, last_row, self.theme, note.as_deref(), None);
        } else if let Some(note) = note {
            frame.render_widget(Clear, last_row);
            frame.render_widget(fit(&note, usize::from(last_row.width)), last_row);
        }
    }

    fn draw_body(&self, frame: &mut Frame, area: Rect, view: Option<&View>) {
        if let Some(help) = &self.help {
            return help.draw(frame, area, self.theme, &self.hits);
        }
        if let (Some(detail), Some(view)) = (&self.detail, view) {
            return detail.draw(frame, area, view, &self.switch_keys());
        }
        self.draw_page(frame, area, view);
    }

    /// The open screen, without what lies on top of it.
    pub(super) fn draw_page(&self, frame: &mut Frame, area: Rect, view: Option<&View>) {
        match (view, self.pages.get(self.open)) {
            (Some(view), Some(page)) => page.screen.draw(frame, area, view),
            _ if self.can_restart() => {}
            _ => frame.render_widget("Loading...", area),
        }
    }

    /// The names of the screens. Numbers are for the tabs of a detail view.
    fn draw_tabs(&self, frame: &mut Frame, area: Rect) {
        let tab = |(index, page): (usize, &Page)| {
            let style = if index == self.open {
                self.theme.selected()
            } else {
                Style::new()
            };
            let name = match page.id {
                // Then it lists all stories in order.
                ScreenId::Backlog if self.board() == BoardKind::Columns => "Stories",
                _ => page.name,
            };
            Span::styled(format!(" {name} "), style)
        };
        let works = self.snapshot.as_ref().and_then(|s| s.works.as_ref());
        let has_works = works.is_some_and(|works| !works.is_empty());
        // Most of the time, nobody has to know that this one exists.
        let is_shown = |(index, page): &(usize, &Page)| {
            page.id != ScreenId::Queue || has_works || *index == self.open
        };
        let pages = || self.pages.iter().enumerate().filter(is_shown);
        let names: Line = pages().map(tab).collect();
        let shows = pages().map(|(_, page)| Cmd::Show(page.id));
        let widths = names.spans.iter().map(Span::width);
        let parts = widths.zip(shows.map(|cmd| Some(Target::Cmd(cmd))));
        self.hits.add_row(area, parts);
        frame.render_widget(names, area);
    }

    /// The message and the keys so far. `area` has a row for each part of it.
    fn draw_bottom(&self, frame: &mut Frame, area: Rect, bottom: Bottom) {
        if let Some(prompt) = &self.prompt {
            let note = self.note.map(|note| self.note_text(note));
            return prompt.draw(frame, area, self.theme, note.as_deref(), Some(&self.hits));
        }
        let Bottom {
            rows,
            style,
            offer,
            offers,
            pending,
        } = bottom;
        if rows.len() > 1 {
            // Panes don't make room for it.
            let whole = across(area);
            frame.render_widget(Clear, whole);
            self.hits.add(whole, Target::Nothing);
        }
        for (text, row) in rows.iter().zip(area.rows()) {
            self.hits.add_row(row, [(width(text), offer.clone())]);
            frame.render_widget(Span::styled(text.as_str(), style), row);
        }
        let Some(last) = area.rows().next_back() else {
            return;
        };
        let mut used = rows.last().map_or(0, |text| width(text));
        for (spans, target) in offers {
            used += if used == 0 { 0 } else { GAP.len() };
            let taken = taken(&spans);
            self.hits.add_row(last, [(used, None), (taken, target)]);
            let from = u16::try_from(used).unwrap_or(u16::MAX);
            let place = Rect {
                x: last.x.saturating_add(from),
                width: last.width.saturating_sub(from),
                ..last
            };
            frame.render_widget(Line::from(spans), place);
            used += taken;
        }
        let pending = Line::styled(pending, self.theme.key());
        frame.render_widget(pending.right_aligned(), last);
    }

    /// What the last rows say, in `columns` and in at most `most` rows. More than
    /// one is only for a message that would be cut otherwise.
    fn bottom(&self, message: Option<Message>, columns: usize, most: usize) -> Bottom {
        let count = self.count.map(|count| count.to_string());
        let is_holding = self.panes.open().is_some_and(Pane::is_holding);
        let held = if is_holding { HELD } else { "" };
        let pending = count.unwrap_or_default() + &display(&self.pending) + held;
        let room = columns.saturating_sub(width(&pending) + 1);
        let Some(message) = message else {
            return Bottom {
                rows: vec![String::new()],
                style: Style::new(),
                offer: None,
                offers: Vec::new(),
                pending,
            };
        };
        let Message { text, more, .. } = message;
        let text = match &message.name {
            Some(name) => with_short_name(&text, name, room),
            None => text,
        };
        let more = match more {
            0 => String::new(),
            more => format!(" ({more} more)"),
        };
        let most = if message.may_grow { most } else { 1 };
        let wanted = width(&text) + width(&more);
        let agent = if message.offers_agent {
            self.draw_agent_offer()
        } else {
            Vec::new()
        };
        let beside = with_gap(&agent);
        let undo = |columns| match &message.offer {
            Some(Target::Undo(undo)) => self.draw_undo(undo, columns),
            _ => Vec::new(),
        };
        // Beside an agent the text says the same, so that counts more.
        let least = (room / 2).saturating_sub(taken(&agent));
        let mut undone = undo(room.saturating_sub(wanted + GAP.len() + beside).max(least));
        let mut left = room.saturating_sub(beside + with_gap(&undone));
        if most > 1 && wanted > left {
            // The offers have a row for themselves then, if they need that.
            undone = undo(room.saturating_sub(beside));
            left = room.saturating_sub(beside + with_gap(&undone));
        }
        let (of_text, of_undo) = if undone.is_empty() {
            (message.offer, None)
        } else {
            (None, message.offer)
        };
        let agent = (agent, Some(Target::Cmd(Cmd::StartAgent)));
        let mut offers = vec![agent, (undone, of_undo)];
        offers.retain(|(spans, _)| !spans.is_empty());
        Bottom {
            rows: in_rows(&text, &more, columns, left, most),
            style: message.style,
            offer: of_text,
            offers,
            pending,
        }
    }

    /// The most important message. It counts as seen.
    fn message(&self) -> Option<Message> {
        if let Some(landing) = self.landing() {
            return Some(Message::new(landing.text, self.theme.key()));
        }
        if self.is_typing() && !self.dialogs.is_empty() {
            let keys = self.panes.way_out.shown();
            let text = format!("Something needs your answer. Press {keys} to see it.");
            let offer = Some(Target::Cmd(Cmd::LeaveTyping));
            let message = Message::new(text, self.theme.warning());
            return Some(Message { offer, ..message });
        }
        if let Some(note) = self.note {
            let (style, offer) = match note {
                Note::HowToQuit | Note::QuitAgain => (Style::new(), Some(Target::Typed(QUIT))),
                Note::NoEngine => (self.theme.danger(), self.offer_restart()),
            };
            let message = Message::new(self.note_text(note), style);
            return Some(Message { offer, ..message });
        }
        if let Some(shown) = self.messages.show() {
            let style = if shown.failed {
                self.theme.danger()
            } else {
                Style::new()
            };
            return Some(Message {
                more: shown.more,
                offer: shown
                    .offer
                    .filter(|offer| self.still_offers(offer))
                    .cloned(),
                offers_agent: shown
                    .agent_for
                    .is_some_and(|story| self.can_start_agent(story)),
                may_grow: shown.is_ours,
                name: shown.name.map(Into::into),
                ..Message::new(shown.text.into(), style)
            });
        }
        let first = if self.is_typing() {
            "Esc and then "
        } else {
            ""
        };
        let engine = match self.engine {
            Engine::Stopped => {
                let key = self.restart_key();
                let text = format!("The engine stopped. Press {first}{key} to restart it.");
                Some(Message::new(text, self.theme.danger()))
            }
            Engine::Starting => {
                let text = "Waiting for the engine...".into();
                Some(Message::new(text, self.theme.active()))
            }
            Engine::Late => Some(Message::new(self.late(first), self.theme.danger())),
            // The question about it says the same.
            Engine::OtherVersion if self.dialogs.is_empty() => {
                Some(Message::new(self.other_version(), self.theme.danger()))
            }
            Engine::OtherVersion | Engine::Connected => None,
        };
        if let Some(message) = engine {
            let offer = self.offer_restart();
            return Some(Message { offer, ..message });
        }
        let problems = self.problems();
        let first = Message::new(clean(problems.first()?), self.theme.warning());
        Some(Message {
            more: problems.len() - 1,
            // It can stay for long, and would hide what a program shows.
            may_grow: !self.has_panes_in_view(),
            ..first
        })
    }

    fn has_panes_in_view(&self) -> bool {
        self.panes.is_shown && self.help.is_none()
    }

    /// Looks as the offer to undo beside it.
    fn draw_agent_offer(&self) -> Vec<Span<'static>> {
        let Some(key) = self.keys_for(Cmd::StartAgent) else {
            return Vec::new();
        };
        vec![
            Span::styled(key + " ", self.theme.key()),
            Span::raw("Start an agent"),
        ]
    }

    /// The engine may know of a newer change by now, or that this one is gone.
    fn still_offers(&self, offer: &Target) -> bool {
        match offer {
            Target::Undo(undo) => self.shown_undo() == Some(undo),
            _ => true,
        }
    }

    fn offer_restart(&self) -> Option<Target> {
        self.can_restart().then_some(Target::Restart)
    }

    /// The pauses and the problems of the engine, except those that the screen
    /// speaks of.
    fn problems(&self) -> Vec<String> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        if !snapshot.has_trouble() {
            return Vec::new();
        }
        let is_covered = self.help.is_some() || self.detail.is_some();
        let page = self.pages.get(self.open).filter(|_| !is_covered);
        let is_said = page.is_some_and(|page| page.screen.says_not_connected(snapshot));
        let is_jira = page.is_some_and(|page| {
            matches!(
                page.id,
                ScreenId::Work | ScreenId::Board | ScreenId::Backlog
            )
        });
        let is_github = self.shows_github();
        // Where a service has no place, nobody misses it.
        let is_needless = |problem: &str| {
            (is_said && is_about_connection(problem))
                || (!is_github && misses(problem, GITHUB))
                || (is_jira && misses(problem, AGENTS))
        };
        let problems = snapshot.problems.iter();
        let problems = problems.filter(|problem| !is_needless(problem));
        self.pauses().into_iter().chain(problems.cloned()).collect()
    }

    /// Whether pull requests, reviews or runs belong to what is open.
    fn shows_github(&self) -> bool {
        let Some(detail) = &self.detail else {
            let page = self.pages.get(self.open);
            return page.is_some_and(|page| page.id == ScreenId::Pipelines);
        };
        match detail.scene() {
            (ItemRef::Pr(_) | ItemRef::Run(_), _) => true,
            (ItemRef::Work(_), _) => false,
            (ItemRef::Story(_), tab) => matches!(tab, Tab::Changes | Tab::Review | Tab::Checks),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_takes_more_rows_only_if_it_would_be_cut() {
        let rows = |text, more, room, most| in_rows(text, more, 10, room, most);
        assert_eq!(rows("one two", "", 10, 5), ["one two"]);
        assert_eq!(rows("one  two", " (1)", 12, 5), ["one  two (1)"]);
        assert_eq!(
            rows("one two three", " (1)", 10, 5),
            ["one two", "three (1)"]
        );
        // Without room for its end beside something else, that has a row for itself.
        assert_eq!(rows("one two three", "", 5, 5), ["one two", "three"]);
        assert_eq!(rows("one two three", "", 4, 5), ["one two", "three", ""]);
        // There is a row even for nothing but spaces.
        assert_eq!(rows("           ", "", 10, 5), [""]);
        // A word that is wider than the window loses nothing either.
        assert_eq!(rows("abcdefghijklm", "", 10, 5), ["abcdefghij", "klm"]);
    }

    #[test]
    fn a_text_that_is_cut_says_so() {
        assert_eq!(in_rows("one two three", " (1)", 10, 10, 1), ["one t… (1)"]);
        let text = "one two three four five six";
        assert_eq!(in_rows(text, "", 10, 10, 2), ["one two", "three fou…"]);
        // Half a row is enough for that, and with less the last one stays free.
        assert_eq!(in_rows(text, "", 10, 5, 2), ["one two", "thre…"]);
        assert_eq!(in_rows(text, "", 10, 4, 2), ["one two …", ""]);
    }

    #[test]
    fn a_name_is_only_cut_as_far_as_that_is_needed() {
        let long = "a name of some length";
        let text = format!("From {long} 2.");
        assert_eq!(with_short_name(&text, long, 29), text);
        assert_eq!(
            with_short_name(&text, long, 28),
            "From a name of some leng… 2."
        );
        // If that isn't enough, the end is cut as well.
        assert_eq!(with_short_name(&text, long, 10), "From a n… 2.");
    }
}
