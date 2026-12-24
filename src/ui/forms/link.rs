//! Which story a pull request belongs to.

use std::cell::Cell;
use std::iter::once;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::text::{Line, Span};

use super::{Form, FormStep, Opened};
use crate::domain::{Deed, Link, Pr, PrId, Snapshot, Story, StoryKey};
use crate::ui::app::hints::{Hint, place};
use crate::ui::hits::{Pane, Target};
use crate::ui::screens::View;
use crate::ui::screens::prompt::input::Input;
use crate::ui::screens::words::link_text;
use crate::ui::text::{clean, fit, pad, width};
use crate::ui::unsaved::is_unsaved;

const NOBODY: &str = "No story";
const DECIDE: &str = "Let the branch and the title decide";
const NOTHING_FOUND: &str = "No story matches.";
const SEARCH: &str = "Search > ";
const CURSOR: &str = "▌";
const GAP: &str = "  ";

/// For `:link`.
pub fn open(id: &PrId, s: &Snapshot) -> Result<Opened, String> {
    let pr = s.prs.iter().find(|pr| pr.id == *id);
    let pr = pr.ok_or("This pull request isn't in the list any more.")?;
    Ok(Opened::Form(Box::new(LinkForm::new(pr, s))))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    Story { key: StoryKey, title: String },
    Nobody,
    Decide,
}

impl Entry {
    fn of(story: &Story) -> Self {
        Self::Story {
            key: story.key.clone(),
            title: story.title.clone(),
        }
    }

    /// What a click names. No key of a story looks like the other two.
    fn id(&self) -> String {
        match self {
            Self::Story { key, .. } => key.0.clone(),
            Self::Nobody => "nobody".into(),
            Self::Decide => "decide".into(),
        }
    }

    fn matches(&self, search: &str) -> bool {
        let has = |text: &str| text.to_lowercase().contains(search);
        match self {
            Self::Story { key, title } => has(&key.0) || has(title),
            Self::Nobody => has(NOBODY),
            Self::Decide => has(DECIDE),
        }
    }

    fn is_key(&self, search: &str) -> bool {
        matches!(self, Self::Story { key, .. } if key.0.to_lowercase() == search)
    }
}

#[derive(Debug)]
struct LinkForm {
    pr: PrId,
    title: String,
    /// What it belongs to now, and why.
    now: String,
    /// What it names first, then the ways without a story, then all others.
    entries: Vec<Entry>,
    search: Input,
    /// Among those that match. Nothing is chosen at first, so that a stray `Enter`
    /// links nothing.
    cursor: Option<usize>,
    /// The first visible entry of the last frame.
    top: Cell<usize>,
}

impl LinkForm {
    fn new(pr: &Pr, s: &Snapshot) -> Self {
        let is_named = |story: &&Story| {
            let mut named = pr.story.iter().chain(&pr.also);
            named.any(|key| *key == story.key)
        };
        // One that Jira doesn't have yet has no key.
        let stories = s.stories.iter().filter(|story| !is_unsaved(&story.key));
        let (named, others): (Vec<_>, Vec<_>) = stories.partition(is_named);
        let decide = (pr.link == Link::Manual).then_some(Entry::Decide);
        let entries = named.into_iter().map(Entry::of);
        let entries = entries.chain(once(Entry::Nobody)).chain(decide);
        Self {
            pr: pr.id.clone(),
            title: clean(&pr.title),
            now: link_text(pr),
            entries: entries.chain(others.into_iter().map(Entry::of)).collect(),
            search: Input::default(),
            cursor: None,
            top: Cell::new(0),
        }
    }

    /// The entries with the typed text, that with exactly this key first.
    fn found(&self) -> Vec<&Entry> {
        let search = self.search.text().trim().to_lowercase();
        let found = self.entries.iter().filter(|entry| entry.matches(&search));
        let (whole, others): (Vec<_>, Vec<_>) = found.partition(|entry| entry.is_key(&search));
        whole.into_iter().chain(others).collect()
    }

    /// Who types something means the first entry that is left.
    fn search_changed(&mut self) {
        self.cursor = (!self.search.text().trim().is_empty()).then_some(0);
    }

    fn move_to(&mut self, index: usize) {
        self.cursor = self
            .found()
            .len()
            .checked_sub(1)
            .map(|last| index.min(last));
    }

    fn send(&self) -> FormStep {
        let found = self.found();
        let Some(entry) = self.cursor.and_then(|at| found.get(at)) else {
            return FormStep::Stay;
        };
        let pr = self.pr.clone();
        let deed = match entry {
            Entry::Story { key, .. } => Deed::Link {
                pr,
                story: Some(key.clone()),
            },
            Entry::Nobody => Deed::Link { pr, story: None },
            Entry::Decide => Deed::ForgetLink { pr },
        };
        FormStep::Send(Box::new(deed.into()))
    }

    fn draw_entries(&self, frame: &mut Frame, area: Rect, view: &View) {
        let found = self.found();
        if found.is_empty() {
            frame.render_widget(Line::styled(NOTHING_FOUND, view.theme.dim()), area);
            return;
        }
        let visible = usize::from(area.height).clamp(1, found.len());
        let cursor = self.cursor.unwrap_or(0).min(found.len() - 1);
        let lowest = (cursor + 1).saturating_sub(visible);
        let highest = cursor.min(found.len() - visible).max(lowest);
        let top = self.top.get().clamp(lowest, highest);
        self.top.set(top);
        let widths = self.entries.iter().filter_map(|entry| match entry {
            Entry::Story { key, .. } => Some(width(&clean(&key.0))),
            _ => None,
        });
        let keys = widths.max().unwrap_or(0);
        let shown = found.iter().enumerate().skip(top);
        for ((index, entry), row) in shown.zip(area.rows()) {
            let text = match entry {
                Entry::Story { key, title } => {
                    format!("{}{GAP}{}", pad(&clean(&key.0), keys), clean(title))
                }
                Entry::Nobody => NOBODY.into(),
                Entry::Decide => DECIDE.into(),
            };
            let text = fit(&text, usize::from(row.width).saturating_sub(GAP.len()));
            let line = if self.cursor == Some(index) {
                let cursor = Span::styled(CURSOR, view.theme.key());
                Line::from(vec![
                    cursor,
                    " ".into(),
                    Span::styled(text, view.theme.selected()),
                ])
            } else {
                Line::raw(format!("{GAP}{text}"))
            };
            frame.render_widget(line, row);
            view.hits.add(row, Target::Choice(entry.id()));
        }
    }

    fn hints(&self) -> Vec<Hint> {
        let key = |keys: &str, what, code| Hint::new(keys, what, Target::key(code));
        let link = self.cursor.is_some() && !self.found().is_empty();
        let link = link.then(|| key("Enter", "Link", KeyCode::Enter));
        let others = [
            key("\u{2193}", "Down", KeyCode::Down),
            key("\u{2191}", "Up", KeyCode::Up),
            key("Esc", "Cancel", KeyCode::Esc),
        ];
        link.into_iter().chain(others).collect()
    }
}

impl Form for LinkForm {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let row = Constraint::Length(1);
        let rows = [row, row, row, row, row, row, Constraint::Fill(1), row, row];
        let [head, title, now, _, search, _, list, _, keys] = Layout::vertical(rows).areas(area);
        let room = usize::from(area.width);
        view.hits.add(area, Target::Pane(Pane::Dialog));
        let question = format!(
            "Which story does {} belong to?",
            clean(&self.pr.to_string())
        );
        frame.render_widget(Line::styled(fit(&question, room), view.theme.title()), head);
        frame.render_widget(Line::raw(fit(&self.title, room)), title);
        let now_text = fit(&format!("Now: {}", self.now), room);
        frame.render_widget(Line::styled(now_text, view.theme.dim()), now);

        // The cursor behind the text needs a column too.
        let limit = room.saturating_sub(width(SEARCH) + 1);
        let (before, after) = self.search.visible(limit);
        let sign = Span::styled(SEARCH, view.theme.key());
        let line = Line::from(vec![sign, Span::raw(format!("{before}{after}"))]);
        frame.render_widget(line, search);
        let column = u16::try_from(width(SEARCH) + width(before)).unwrap_or(0);
        frame.set_cursor_position(Position::new(search.x + column, search.y));
        let text = Target::Input {
            text: self.search.text().into(),
            limit,
        };
        view.hits
            .add_row(search, [(width(SEARCH), None), (limit + 1, Some(text))]);

        self.draw_entries(frame, list, view);
        let hints = self.hints();
        let line: Line = hints
            .iter()
            .flat_map(|hint| hint.draw(view.theme))
            .collect();
        frame.render_widget(line, keys);
        place(view.hits, keys, &hints);
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        match key.code {
            KeyCode::Esc => return FormStep::Close,
            KeyCode::Enter => return self.send(),
            KeyCode::Down => self.move_to(self.cursor.map_or(0, |at| at + 1)),
            KeyCode::Up => self.move_to(self.cursor.map_or(0, |at| at.saturating_sub(1))),
            _ => {
                let before = self.search.text().to_string();
                self.search.on_key(key);
                if self.search.text() != before {
                    self.search_changed();
                }
            }
        }
        FormStep::Stay
    }

    fn on_choice(&mut self, id: &str, is_double: bool) -> FormStep {
        let index = self.found().iter().position(|entry| entry.id() == id);
        let Some(index) = index else {
            return FormStep::Stay;
        };
        self.cursor = Some(index);
        if is_double {
            return self.send();
        }
        FormStep::Stay
    }

    fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        self.search.point(text, limit, column);
    }

    fn on_paste(&mut self, text: &str) {
        self.search.insert(text);
        self.search_changed();
    }
}
