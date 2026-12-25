//! Why a run failed, on the whole screen, and the log of a step.

mod page;
mod text;

use crossterm::event::{KeyCode, KeyEvent};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Clear;

use self::page::Page;
use self::text::{LogOf, MESSAGE, whole, why};
use super::View;
use super::detail::doc::GAP;
use super::detail::frame::with_margin;
use super::detail::pager::Pager;
use super::detail::shorten::fit_line;
use super::looks::failure_of;
use super::words::{run_mark, run_word};
use crate::domain::{Run, Snapshot, Subject};
use crate::ui::app::{Hint, place};
use crate::ui::forms::{Form, FormStep, Opened};
use crate::ui::hits::Target;
use crate::ui::text::clean;
use crate::ui::theme::Theme;

/// So many lines stand above the message when a log opens.
const ABOVE: usize = 5;

/// For the run with this ID.
pub fn open(run: u64, s: &Snapshot) -> Result<Opened, String> {
    let run = s.runs.iter().find(|known| known.id == run);
    let run = run.ok_or("This run isn't there any more.")?;
    Ok(Opened::Form(Box::new(Why {
        run: run.clone(),
        found: Page::new(Pager::default()),
        log: None,
    })))
}

/// What the rows depend on.
#[derive(Debug, PartialEq)]
struct Basis {
    width: usize,
    theme: Theme,
    read: Option<Timestamp>,
    run: Run,
}

/// What it shows comes from the looks of the view, so that nothing is kept twice.
#[derive(Debug)]
struct Why {
    /// As it was when this opened.
    run: Run,
    found: Page<Basis>,
    /// The log in front, if one is open.
    log: Option<(LogOf, Page<Basis>)>,
}

impl Why {
    fn log_subject(&self, log: &LogOf) -> Subject {
        Subject::Log {
            repo: self.run.repo.clone(),
            run: self.run.id,
            job: log.job,
            step: log.step.as_ref().map(|step| step.number),
        }
    }

    /// The same attempt, as far as anyone knows by now.
    fn newest<'a>(&'a self, s: &'a Snapshot) -> &'a Run {
        let is_same = |run: &&Run| (run.id, run.attempt) == (self.run.id, self.run.attempt);
        s.runs.iter().find(is_same).unwrap_or(&self.run)
    }

    fn page(&mut self) -> &mut Page<Basis> {
        match &mut self.log {
            Some((_, page)) => page,
            None => &mut self.found,
        }
    }

    /// The log for the row with the cursor.
    fn log_at_cursor(&self) -> Option<LogOf> {
        let (text, row) = self.found.at_cursor()?;
        text.log_at(row).cloned()
    }

    fn open_log(&mut self) -> FormStep {
        let Some(log) = self.log_at_cursor().filter(|_| self.log.is_none()) else {
            return FormStep::Stay;
        };
        let at = self.log_subject(&log);
        let pager = match &log.message {
            Some(_) => Pager::at_part(MESSAGE.into()).below(ABOVE),
            None => Pager::default(),
        };
        self.log = Some((log, Page::new(pager)));
        FormStep::Look(at)
    }

    fn hints(&self) -> Vec<Hint> {
        let key = |keys: &str, what, code| Hint::new(keys, what, Target::key(code));
        let page = self.log.as_ref().map_or(&self.found, |(_, page)| page);
        if page.is_typing() {
            return vec![
                key("Enter", "Keep", KeyCode::Enter),
                key("Esc", "Cancel", KeyCode::Esc),
            ];
        }
        let back = match &self.log {
            _ if page.is_searching() => "End search",
            Some(_) => "Back",
            None => "Close",
        };
        let opens = self.log.is_none() && self.log_at_cursor().is_some();
        let open = opens.then(|| key("Enter", "Whole log", KeyCode::Enter));
        let next = page.is_searching().then(|| {
            [
                key("n", "Next", KeyCode::Char('n')),
                key("N", "Previous", KeyCode::Char('N')),
            ]
        });
        let search = page.has_rows();
        let search = search.then(|| key("/", "Search", KeyCode::Char('/')));
        let next = next.into_iter().flatten().chain(search);
        let back = key("Esc", back, KeyCode::Esc);
        open.into_iter().chain(next).chain([back]).collect()
    }

    /// The run, or the job whose log is in front.
    fn title(&self, run: &Run, width: usize, theme: Theme) -> Line<'static> {
        let dim = |text: String| Span::styled(text, theme.dim());
        let (state, name, about) = match &self.log {
            Some((log, _)) => {
                let step = log.step.as_ref().map(|step| clean(&step.name));
                let step = step.unwrap_or_else(|| "all steps".into());
                (log.state, &log.name, format!("{GAP}Log of {step}"))
            }
            None => {
                let [repo, branch] = [&run.repo, &run.branch].map(|text| clean(text));
                let state = run_word(run.state);
                let about = format!("{GAP}{state}{GAP}{repo}{GAP}{branch}");
                (run.state, &run.workflow, about)
            }
        };
        let mark = run_mark(state, theme);
        let symbol = Span::styled(format!("{} ", mark.symbol), mark.style);
        let name = Span::styled(clean(name), theme.title());
        fit_line(vec![symbol, name, dim(about)], width).0
    }
}

impl Form for Why {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        // The column for the cursor can still have that of the page behind.
        frame.render_widget(Clear, with_margin(area));
        let rows = [
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
        ];
        let [title, _, body, keys] = Layout::vertical(rows).areas(area);
        let run = self.newest(view.snapshot);
        let width = usize::from(area.width);
        let theme = view.theme;
        frame.render_widget(self.title(run, width, theme), title);

        let basis = |at: &Subject| Basis {
            width,
            theme,
            read: view.looks.read_at(at),
            run: run.clone(),
        };
        let with = (view.hits, theme);
        match &self.log {
            Some((log, page)) => {
                let at = self.log_subject(log);
                let make = || whole(view.looks.log(&at), log, run, width, theme);
                page.draw(frame, body, with, (basis(&at), make));
            }
            None => {
                let at = failure_of(&self.run);
                let make = || why(view.looks.failure(&self.run), run, width, theme);
                self.found.draw(frame, body, with, (basis(&at), make));
            }
        }

        let hints = self.hints();
        let line = Line::from_iter(hints.iter().flat_map(|hint| hint.draw(theme)));
        frame.render_widget(line, keys);
        place(view.hits, keys, hints.iter());
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        if self.page().on_key(key) {
            return FormStep::Stay;
        }
        match key.code {
            KeyCode::Enter => self.open_log(),
            KeyCode::Esc if self.log.take().is_some() => FormStep::Look(failure_of(&self.run)),
            KeyCode::Esc => FormStep::Close,
            _ => FormStep::Stay,
        }
    }

    fn on_choice(&mut self, id: &str, is_double: bool) -> FormStep {
        if self.page().on_choice(id) && is_double {
            return self.open_log();
        }
        FormStep::Stay
    }

    fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        self.page().on_point(text, limit, column);
    }

    fn on_paste(&mut self, text: &str) {
        self.page().on_paste(text);
    }

    fn first_look(&self) -> Option<Subject> {
        Some(failure_of(&self.run))
    }
}
