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
use crate::ui::text::{clean, fit, width};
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
}

impl Message {
    fn new(text: String, style: Style) -> Self {
        Self {
            text,
            more: 0,
            style,
            offer: None,
            offers_agent: false,
        }
    }
}

impl App {
    pub fn draw(&self, frame: &mut Frame, now: Timestamp) {
        self.keep_last_frame();
        self.drawn_at.set(now);
        let window = frame.area();
        let too_small = window.width < MIN_WIDTH || window.height < MIN_HEIGHT;
        self.too_small.set(too_small);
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
        let wide = Rect {
            height: rule.height + body.height,
            ..rule
        };
        if self.panes.is_shown && self.help.is_none() {
            self.draw_panes(frame, wide, view.as_ref());
        } else {
            let line = "─".repeat(usize::from(rule.width));
            frame.render_widget(Line::styled(line, self.theme.dim()), rule);
            self.draw_body(frame, body, view.as_ref());
        }
        // A screen may offer other keys in a window of another size.
        self.draw_hints(frame, hints);
        self.draw_bottom(frame, bottom);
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

    fn draw_bottom(&self, frame: &mut Frame, area: Rect) {
        if let Some(prompt) = &self.prompt {
            let note = self.note.map(|note| self.note_text(note));
            return prompt.draw(frame, area, self.theme, note.as_deref(), Some(&self.hits));
        }
        let count = self.count.map(|count| count.to_string());
        let is_holding = self.panes.open().is_some_and(Pane::is_holding);
        let held = if is_holding { HELD } else { "" };
        let pending = count.unwrap_or_default() + &display(&self.pending) + held;
        let room = usize::from(area.width).saturating_sub(width(&pending) + 1);
        if let Some(Message {
            text,
            more,
            style,
            offer,
            offers_agent,
        }) = self.message()
        {
            let more = match more {
                0 => String::new(),
                more => format!(" ({more} more)"),
            };
            let taken = |spans: &[Span]| spans.iter().map(Span::width).sum::<usize>();
            let agent = if offers_agent {
                self.draw_agent_offer()
            } else {
                Vec::new()
            };
            let undo = match &offer {
                Some(Target::Undo(undo)) => {
                    let gaps = GAP.len() * if agent.is_empty() { 1 } else { 2 };
                    let wanted = width(&text) + width(&more) + gaps + taken(&agent);
                    // Beside an agent the text says the same, so that counts more.
                    let least = (room / 2).saturating_sub(taken(&agent));
                    self.draw_undo(undo, room.saturating_sub(wanted).max(least))
                }
                _ => Vec::new(),
            };
            let (of_text, of_undo) = if undo.is_empty() {
                (offer, None)
            } else {
                (None, offer)
            };
            let own: Vec<_> = [(agent, Some(Target::Cmd(Cmd::StartAgent))), (undo, of_undo)]
                .into_iter()
                .filter(|(spans, _)| !spans.is_empty())
                .collect();
            let all: usize = own.iter().map(|(spans, _)| taken(spans) + GAP.len()).sum();
            let text = fit(&text, room.saturating_sub(width(&more) + all)) + &more;
            let mut parts = vec![(width(&text), of_text)];
            let mut line = Line::from(Span::styled(text, style));
            for (spans, target) in own {
                parts.extend([(GAP.len(), None), (taken(&spans), target)]);
                line.push_span(Span::raw(GAP));
                line.extend(spans);
            }
            self.hits.add_row(area, parts);
            frame.render_widget(line, area);
        }
        let pending = Line::styled(pending, self.theme.key());
        frame.render_widget(pending.right_aligned(), area);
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
            ..first
        })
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
