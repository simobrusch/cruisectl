//! Draws the frame, the open screen and what lies on top of it.

use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};

use super::{App, Engine, Note, header};
use crate::domain::{ItemRef, work_list};
use crate::ui::key::display;
use crate::ui::screens::View;
use crate::ui::screens::detail::Tab;
use crate::ui::screens::prompt::Kind;
use crate::ui::screens::{AGENTS, GITHUB, is_about_connection, misses};
use crate::ui::text::{clean, fit, width};
use crate::ui::theme::Theme;
use crate::ui::{Cmd, ScreenId};

const MIN_WIDTH: u16 = 80;
const MIN_HEIGHT: u16 = 24;
const TOO_SMALL: &str = "Please make the window at least 80x24.";

/// A key and what it does.
pub(super) type Hint = (String, &'static str);

impl App {
    pub fn draw(&self, frame: &mut Frame, now: Timestamp) {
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
        let view = self.snapshot.as_ref().zip(work.as_ref());
        let view = view.map(|(snapshot, work)| View {
            snapshot,
            work,
            now,
            time_zone: &self.time_zone,
            theme: self.theme,
        });
        self.draw_header(frame, top, tabs, view.as_ref());
        let line = "─".repeat(usize::from(rule.width));
        frame.render_widget(Line::styled(line, self.theme.dim()), rule);
        self.draw_body(frame, body, view.as_ref());
        // A screen may offer other keys in a window of another size.
        frame.render_widget(self.hint_line(usize::from(hints.width)), hints);
        self.draw_bottom(frame, bottom);
        if let Some(dialog) = self.dialogs.front().filter(|_| self.prompt.is_none()) {
            let waiting = self.dialogs.len() - 1;
            dialog.draw(frame, body, self.theme, now, waiting);
        }
    }

    /// The sprint with the counters, and the names of the screens with the age
    /// of the data.
    fn draw_header(&self, frame: &mut Frame, top: Rect, tabs: Rect, view: Option<&View>) {
        frame.render_widget(self.tabs(), tabs);
        let Some(view) = view else {
            return;
        };
        let (left, right) = header::sprint_and_counters(view, top.width);
        frame.render_widget(left, top);
        frame.render_widget(right.right_aligned(), top);
        // A styled line would dim the names of the screens as well.
        let age = Line::from(Span::styled(header::age(view), self.theme.dim()));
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
            prompt.draw(frame, last_row, self.theme, note.as_deref());
        } else if let Some(note) = note {
            frame.render_widget(Clear, last_row);
            frame.render_widget(fit(&note, usize::from(last_row.width)), last_row);
        }
    }

    fn draw_body(&self, frame: &mut Frame, area: Rect, view: Option<&View>) {
        if let Some(help) = &self.help {
            return help.draw(frame, area, self.theme);
        }
        if let (Some(detail), Some(view)) = (&self.detail, view) {
            let keys = [Cmd::MoveLeft, Cmd::MoveRight].map(|cmd| self.keys_for(cmd));
            let keys: Vec<String> = keys.into_iter().flatten().collect();
            return detail.draw(frame, area, view, &keys.join("/"));
        }
        match (view, self.pages.get(self.open)) {
            (Some(view), Some(page)) => page.screen.draw(frame, area, view),
            _ if self.can_restart() => {}
            _ => frame.render_widget("Loading...", area),
        }
    }

    /// The names of the screens. Numbers are for the tabs of a detail view.
    fn tabs(&self) -> Line<'static> {
        let tab = |(index, name): (usize, &str)| {
            let style = if index == self.open {
                self.theme.selected()
            } else {
                Style::new()
            };
            Span::styled(format!(" {name} "), style)
        };
        let names = self.pages.iter().map(|page| page.name);
        names.enumerate().map(tab).collect()
    }

    /// The keys that work now. If they do not all fit, the last ones stay.
    fn hint_line(&self, limit: usize) -> Line<'static> {
        let (optional, fixed) = self.hints();
        let more = Span::styled("…", self.theme.dim());
        let columns = |hints: &[Hint]| -> usize { hints.iter().map(hint_width).sum() };
        let all_fit = columns(&optional) + columns(&fixed) <= limit + HINT_GAP.len();
        let reserved = columns(&fixed)
            + if all_fit {
                0
            } else {
                more.width() + HINT_GAP.len()
            };
        let mut used = reserved;
        let shown = optional.iter().take_while(|hint| {
            used += hint_width(hint);
            used <= limit + HINT_GAP.len()
        });
        let mut spans: Vec<Span> = shown.flat_map(|hint| draw_hint(hint, self.theme)).collect();
        if !all_fit {
            spans.extend([more, Span::raw(HINT_GAP)]);
        }
        spans.extend(fixed.iter().flat_map(|hint| draw_hint(hint, self.theme)));
        Line::from(spans)
    }

    /// Hints that may be left out, and those that always stay.
    fn hints(&self) -> (Vec<Hint>, Vec<Hint>) {
        let fixed = |hints: &[(&str, &'static str)]| {
            let owned = hints.iter().map(|(keys, what)| (keys.to_string(), *what));
            (Vec::new(), owned.collect())
        };
        match &self.prompt {
            Some(prompt) if prompt.kind == Kind::Filter => {
                let keep = match self.detail {
                    Some(_) => "Keep the search",
                    None => "Keep the filter",
                };
                let mut hints = vec![("Enter", keep), ("Esc", "Clear it")];
                let page = self.pages.get(self.open).filter(|_| self.detail.is_none());
                if page.is_some_and(|page| page.id == ScreenId::Board) {
                    hints.extend([("@name", "One person"), ("@me", "Mine")]);
                }
                return fixed(&hints);
            }
            Some(_) => {
                return fixed(&[("Enter", "Run"), ("Tab", "Complete"), ("Esc", "Cancel")]);
            }
            // The question shows its own keys.
            None if !self.dialogs.is_empty() => return (Vec::new(), Vec::new()),
            None => {}
        }
        if self.help.is_some() {
            let keys = [Cmd::MoveDown, Cmd::MoveUp, Cmd::CommandPrompt, Cmd::Back];
            return (Vec::new(), self.key_hints(&keys));
        }
        let optional = match (self.engine, &self.snapshot, self.pages.get(self.open)) {
            (Engine::Stopped | Engine::OtherVersion, _, _) => {
                vec![(self.restart_key(), "Restart the engine")]
            }
            (Engine::Connected, Some(snapshot), Some(page)) => {
                let available = match &self.detail {
                    Some(detail) => detail.available(snapshot),
                    None => {
                        let can_open = page.screen.current(snapshot).is_some();
                        in_order(page.screen.available(snapshot), can_open)
                    }
                };
                self.key_hints(&available)
            }
            _ => Vec::new(),
        };
        (optional, self.key_hints(&[Cmd::CommandPrompt, Cmd::Help]))
    }

    /// Commands without a key are left out.
    fn key_hints(&self, cmds: &[Cmd]) -> Vec<Hint> {
        let hint = |cmd: &Cmd| {
            let mut bindings = self.keymap.bindings().iter();
            let binding = bindings.find(|binding| binding.action.cmd == *cmd)?;
            let what = match cmd {
                Cmd::Filter if self.detail.is_some() => "Search",
                Cmd::Filter => "Filter",
                Cmd::Browser => "Browser",
                Cmd::Reload => "Reload",
                _ => binding.action.description,
            };
            Some((display(binding.keys.first()?), what))
        };
        cmds.iter().filter_map(hint).collect()
    }

    fn draw_bottom(&self, frame: &mut Frame, area: Rect) {
        if let Some(prompt) = &self.prompt {
            let note = self.note.map(|note| self.note_text(note));
            return prompt.draw(frame, area, self.theme, note.as_deref());
        }
        let pending = display(&self.pending);
        let room = usize::from(area.width).saturating_sub(width(&pending) + 1);
        if let Some((text, more, style)) = self.message() {
            let more = match more {
                0 => String::new(),
                more => format!(" ({more} more)"),
            };
            let text = fit(&text, room.saturating_sub(width(&more))) + &more;
            frame.render_widget(Line::styled(text, style), area);
        }
        let pending = Line::styled(pending, self.theme.key());
        frame.render_widget(pending.right_aligned(), area);
    }

    /// The most important message, and how many of its kind wait behind it. It
    /// counts as seen.
    fn message(&self) -> Option<(String, usize, Style)> {
        if let Some(note) = self.note {
            let style = match note {
                Note::HowToQuit => Style::new(),
                Note::NoEngine => self.theme.danger(),
            };
            return Some((self.note_text(note), 0, style));
        }
        if let Some(shown) = self.messages.show() {
            let style = if shown.failed {
                self.theme.danger()
            } else {
                Style::new()
            };
            return Some((shown.text.into(), shown.more, style));
        }
        match self.engine {
            Engine::Stopped => {
                let key = self.restart_key();
                let text = format!("The engine stopped. Press {key} to restart it.");
                return Some((text, 0, self.theme.danger()));
            }
            Engine::Starting => {
                return Some(("Waiting for the engine...".into(), 0, self.theme.active()));
            }
            // The question about it says the same.
            Engine::OtherVersion if self.dialogs.is_empty() => {
                return Some((self.other_version(), 0, self.theme.danger()));
            }
            Engine::OtherVersion | Engine::Connected => {}
        }
        let problems = self.problems();
        let first = clean(problems.first()?);
        Some((first, problems.len() - 1, self.theme.warning()))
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
            (ItemRef::Story(_), tab) => matches!(tab, Tab::Changes | Tab::Review | Tab::Checks),
        }
    }
}

/// A small window has no room for the last ones, so the way back comes first
/// and opening an item before the special keys of a screen.
fn in_order(own: Vec<Cmd>, can_open: bool) -> Vec<Cmd> {
    let (mut cmds, others): (Vec<_>, Vec<_>) = own.into_iter().partition(|cmd| *cmd == Cmd::Back);
    cmds.extend(others);
    if can_open {
        let filter = cmds.iter().position(|cmd| *cmd == Cmd::Filter);
        cmds.insert(filter.map_or(cmds.len(), |index| index + 1), Cmd::Open);
    }
    cmds
}

const HINT_GAP: &str = "   ";

/// A key and what it does, with a gap behind.
pub(super) fn draw_hint((keys, what): &Hint, theme: Theme) -> [Span<'static>; 2] {
    [
        Span::styled(keys.clone(), theme.key()),
        Span::raw(format!(" {what}{HINT_GAP}")),
    ]
}

fn hint_width((keys, what): &Hint) -> usize {
    width(keys) + 1 + width(what) + HINT_GAP.len()
}
