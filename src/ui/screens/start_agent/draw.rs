//! How the form before the start of an agent looks.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{AgentSheet, Row};
use crate::domain::{AgentKind, ByItself};
use crate::ui::app::{Hint, place};
use crate::ui::hits::{Hits, Pane, Target};
use crate::ui::screens::new_story::draw_frame;
use crate::ui::text::{clean, cut_rows, fit, pad, width, wrap};
use crate::ui::theme::Theme;

const CURSOR: &str = "▌";
/// Columns for the names of the rows, with the cursor.
const LABELS: usize = 10;
/// Rows of the reason why something isn't possible.
const MOST_REASONS: usize = 6;
/// Rows that are always there: the names of the two texts, one row of each, and the keys.
const LEAST: usize = 5;
const TOO_SMALL: &str = "Make the window larger to see all that you agree to.";
/// Before a row of the task in what a click names. The rows of the instructions come
/// before.
const TASK: usize = usize::MAX;
const LIVE: &str = "in a terminal, with you";
const BY_ITSELF: &str = "by itself, and asks you when it needs you";
const NO_TESTS: &str =
    "Your settings name no test command for this repo, so nobody tests what it builds.";
const NOT_TOLD: &str =
    "This one doesn't get what you wrote for an agent in a terminal. It stays here.";
const BACK: &str = "back";
const NEXT: &str = "next";
const ROWS: [(Row, &str); 4] = [
    (Row::Repo, "repo"),
    (Row::Agent, "agent"),
    (Row::How, "how"),
    (Row::Move, "move"),
];

/// What a click on an arrow or a name means: the row, and whether it goes forward.
pub(super) fn of_choice(id: &str) -> Option<(Row, bool)> {
    let (name, way) = id.split_once(' ')?;
    let (row, _) = ROWS.iter().find(|(_, other)| *other == name)?;
    Some((*row, way == NEXT))
}

/// The row of the instructions that was clicked, or `None` for the other text.
pub(super) fn of_field(row: usize) -> Option<usize> {
    (row != TASK).then_some(row)
}

fn choice(row: Row, way: &str) -> Option<Target> {
    let (_, name) = ROWS.iter().find(|(other, _)| *other == row)?;
    Some(Target::Choice(format!("{name} {way}")))
}

/// What a row shows, and whether there is something else to choose.
struct Value {
    row: Row,
    name: &'static str,
    /// All of it, since the user agrees to it.
    rows: Vec<String>,
    is_choice: bool,
}

impl AgentSheet {
    /// `doing` stands in the place of the keys while the user waits.
    pub fn draw(
        &self,
        frame: &mut Frame,
        body: Rect,
        theme: Theme,
        hits: &Hits,
        doing: Option<&str>,
    ) {
        let inside = draw_frame(frame, body, theme, &title(&self.offer.story.0));
        hits.add(inside, Target::Pane(Pane::Dialog));
        let columns = usize::from(inside.width);
        let values = self.values(columns);
        let values_height = values.iter().map(|value| value.rows.len()).sum();
        let reasons = self.reasons(columns);
        let fixed = 1 + values_height + self.branch(columns).len();
        let has_room =
            |about: &Vec<String>| fixed + about.len() + reasons.len() <= usize::from(inside.height);
        let about = self.about(columns, true);
        // The user has read how it works before there was a reason.
        let about = Some(about)
            .filter(|about| reasons.is_empty() || has_room(about))
            .unwrap_or_else(|| self.about(columns, false));
        // Of the two texts, only the keys are left when there is something else to read.
        let least = if self.is_alone {
            1 + about.len()
        } else {
            LEAST
        };
        let used = least + values_height + self.branch(columns).len();
        let free = usize::from(inside.height).checked_sub(used + usize::from(!reasons.is_empty()));
        self.is_cut.set(free.is_none());
        let Some(free) = free else {
            return draw_alone(frame, inside, hits, (TOO_SMALL, theme.warning()), theme);
        };
        let gap = free.min(1);
        let reasons = cut_rows(reasons, 1 + free - gap, columns);
        let height = |lines: usize| Constraint::Length(u16::try_from(lines).unwrap_or(0));
        // The one that has the keys gets more room.
        let share = |row| Constraint::Fill(if self.focus == row { 2 } else { 1 });
        let texts = if self.is_alone {
            [
                height(about.len()),
                height(0),
                height(0),
                Constraint::Fill(1),
            ]
        } else {
            [height(1), share(Row::Told), height(1), share(Row::Task)]
        };
        let [first, second, third, fourth] = texts;
        let [
            top,
            branch,
            _,
            told_name,
            told,
            task_name,
            task,
            below,
            keys,
        ] = Layout::vertical([
            height(values_height),
            height(self.branch(columns).len()),
            height(gap),
            first,
            second,
            third,
            fourth,
            height(reasons.len()),
            height(1),
        ])
        .areas(inside);
        let mut rows = top.rows();
        for value in &values {
            self.draw_value(frame, &mut rows, value, theme, hits);
        }
        self.draw_branch(frame, branch, theme);
        if self.is_alone {
            let about: Vec<Line> = about.into_iter().map(Line::raw).collect();
            frame.render_widget(Paragraph::new(about), indented(told_name));
        } else {
            let title = self.draw_told(frame, told, hits);
            self.draw_name(frame, told_name, Row::Told, &title, theme);
            self.draw_task(frame, task_name, task, theme, hits);
        }
        let reasons: Vec<Line> = reasons
            .into_iter()
            .map(|row| Line::styled(row, theme.danger()))
            .collect();
        frame.render_widget(Paragraph::new(reasons), below);
        let hints = self.hints(doing.is_some());
        let mut line = Line::default();
        let mut used = 0;
        if let Some(doing) = doing {
            // Until there is an answer, a click on the form does nothing.
            hits.add(inside, Target::Nothing);
            let close: usize = hints.iter().map(|hint| hint.width() + 3).sum();
            let text = fit(doing, columns.saturating_sub(close)) + "   ";
            used = width(&text);
            line.push_span(Span::styled(text, theme.active()));
        }
        line.extend(hints.iter().flat_map(|hint| hint.draw(theme)));
        frame.render_widget(line, keys);
        let used = u16::try_from(used).unwrap_or(0).min(keys.width);
        let keys = Rect {
            x: keys.x + used,
            width: keys.width - used,
            ..keys
        };
        place(hits, keys, &hints);
    }

    fn values(&self, columns: usize) -> Vec<Value> {
        // With room for the arrows.
        let rows = |text: &str| wrap(text, columns.saturating_sub(LABELS + 4));
        let counted = |text: String, at: usize, all: usize| {
            if all > 1 {
                rows(&format!("{text} ({} of {all})", at + 1))
            } else {
                rows(&text)
            }
        };
        let repo = self.repo().map_or("None".into(), |repo| clean(&repo.name));
        let model = |agent: &AgentKind| match &agent.by_itself {
            Ok(alone) if self.is_alone => alone.model.clone(),
            Err(_) if self.is_alone => None,
            _ => agent.model.clone(),
        };
        let agent = self
            .agent()
            .map(|agent| named(&agent.name, model(agent).as_deref()));
        let mut values = vec![
            Value {
                row: Row::Repo,
                name: "Repo",
                rows: counted(repo, self.repo, self.repos()),
                is_choice: self.repos() > 1,
            },
            Value {
                row: Row::Agent,
                name: "Agent",
                rows: counted(
                    agent.unwrap_or_else(|| "None".into()),
                    self.agent,
                    self.agents(),
                ),
                is_choice: self.agents() > 1,
            },
        ];
        if self.offer.by_itself.is_some() {
            values.push(Value {
                row: Row::How,
                name: "Works",
                rows: rows(if self.is_alone { BY_ITSELF } else { LIVE }),
                is_choice: true,
            });
        }
        if let Some(way) = &self.way {
            let text = if self.is_moved {
                format!("goes from {} to {}", clean(&way.from), clean(&way.to))
            } else {
                format!("stays in {}", clean(&way.from))
            };
            values.push(Value {
                row: Row::Move,
                name: "Story",
                rows: rows(&text),
                is_choice: true,
            });
        } else if let Some(column) = &self.moved_to {
            values.push(Value {
                row: Row::Move,
                name: "Story",
                rows: rows(&format!("is in {} now, so it stays there", clean(column))),
                is_choice: false,
            });
        }
        values
    }

    /// What the user agrees to if the agent works by itself.
    fn about(&self, columns: usize, with_how: bool) -> Vec<String> {
        let Some(limits) = self.offer.by_itself.filter(|_| self.is_alone) else {
            return Vec::new();
        };
        let ByItself { hours, dollars } = limits;
        let hours = match hours {
            1 => "1 hour".into(),
            hours => format!("{hours} hours"),
        };
        let how = format!(
            "It plans, builds, tests and commits the story, one step after the other. It asks \
             you before it goes on after {hours} or ${dollars} of work, as your settings say \
             under [loop]. If others are at work, it waits for its turn. :queue shows how far \
             it is."
        );
        let mut texts: Vec<String> = with_how.then_some(how).into_iter().collect();
        if let Some(Ok(alone)) = self.agent().map(|agent| &agent.by_itself) {
            let reviewer = named(&alone.reviewer.name, alone.reviewer.model.as_deref());
            texts.push(format!(
                "After the push, a second agent reviews it: {reviewer}."
            ));
        }
        if let Some(me) = &self.me {
            texts.push(format!("On GitHub, it acts as {}.", clean(me)));
        }
        if self.repo().is_some_and(|repo| !repo.has_tests) {
            texts.push(NO_TESTS.into());
        }
        if self.has_own_words() {
            texts.push(NOT_TOLD.into());
        }
        let columns = columns.saturating_sub(1);
        texts.iter().flat_map(|text| wrap(text, columns)).collect()
    }

    fn draw_value(
        &self,
        frame: &mut Frame,
        rows: &mut impl Iterator<Item = Rect>,
        value: &Value,
        theme: Theme,
        hits: &Hits,
    ) {
        let last = value.rows.len().saturating_sub(1);
        for ((at, text), row) in value.rows.iter().enumerate().zip(rows) {
            let label = if at == 0 {
                self.label(value.row, value.name, theme)
            } else {
                [Span::raw(pad("", LABELS)), Span::raw("")]
            };
            let sign = |sign: &'static str, is_there: bool| {
                let sign = if is_there { sign } else { "  " };
                Span::styled(sign, theme.key())
            };
            let text_of_row = Span::raw(text.clone());
            if !value.is_choice {
                let line: Line = label.into_iter().chain([text_of_row]).collect();
                frame.render_widget(line, row);
                continue;
            }
            let shown = [
                sign("\u{2190} ", at == 0),
                text_of_row,
                sign(" \u{2192}", at == last),
            ];
            frame.render_widget(label.into_iter().chain(shown).collect::<Line>(), row);
            let parts = [
                (LABELS, None),
                (2, choice(value.row, if at == 0 { BACK } else { NEXT })),
                (width(text) + 2, choice(value.row, NEXT)),
            ];
            hits.add_row(row, parts);
        }
    }

    fn label(&self, row: Row, name: &str, theme: Theme) -> [Span<'static>; 2] {
        let has_focus = self.focus == row;
        let sign = if has_focus { CURSOR } else { " " };
        let style = if has_focus { theme.key() } else { theme.dim() };
        [
            Span::styled(sign, theme.key()),
            Span::styled(pad(name, LABELS - 1), style),
        ]
    }

    fn draw_branch(&self, frame: &mut Frame, row: Rect, theme: Theme) {
        for (at, (part, row)) in self
            .branch(row.width.into())
            .into_iter()
            .zip(row.rows())
            .enumerate()
        {
            let name = if at == 0 { "Branch" } else { "" };
            let name = Span::styled(format!(" {}", pad(name, LABELS - 1)), theme.dim());
            frame.render_widget(Line::from(vec![name, Span::raw(part)]), row);
        }
    }

    /// All of its name, since the user agrees to it.
    fn branch(&self, columns: usize) -> Vec<String> {
        match self.repo().map(|repo| &repo.branch) {
            Some(Ok(branch)) => wrap(&clean(branch), columns.saturating_sub(LABELS)),
            _ => Vec::new(),
        }
    }

    fn draw_name(&self, frame: &mut Frame, area: Rect, row: Row, name: &str, theme: Theme) {
        let has_focus = self.focus == row;
        let style = if has_focus { theme.key() } else { theme.dim() };
        let sign = if has_focus { CURSOR } else { " " };
        let line = Line::from(vec![
            Span::styled(sign, theme.key()),
            Span::styled(fit(name, usize::from(area.width).saturating_sub(1)), style),
        ]);
        frame.render_widget(line, area);
    }

    /// Returns the title, which says whether there is more than what is visible.
    fn draw_told(&self, frame: &mut Frame, area: Rect, hits: &Hits) -> String {
        let area = indented(area);
        // The cursor behind the last letter needs a column too.
        let columns = usize::from(area.width).saturating_sub(1);
        let visible = self.told.view(columns, usize::from(area.height));
        let rows = self.told.rows();
        let field = |row| Target::Field {
            row,
            limit: columns,
        };
        hits.add(area, field(rows.len().saturating_sub(1)));
        for (at, row) in visible.clone().zip(area.rows()) {
            frame.render_widget(Line::raw(self.told.shown(&rows[at])), row);
            hits.add(row, field(at));
        }
        if self.focus == Row::Told {
            let place = self.told.place();
            let y = area.y + small(place.row.saturating_sub(visible.start));
            let x = (area.x + small(place.column)).min(area.right().saturating_sub(1));
            frame.set_cursor_position(Position::new(x, y));
        }
        let place = [visible.start + 1, visible.end, rows.len()];
        titled("You tell the agent", visible.len(), place)
    }

    fn draw_task(&self, frame: &mut Frame, name: Rect, area: Rect, theme: Theme, hits: &Hits) {
        let area = indented(area);
        let columns = usize::from(area.width);
        let (rows, place) = self.task.view(columns, usize::from(area.height));
        let title = titled("It also gets this", rows.len(), place);
        self.draw_name(frame, name, Row::Task, &title, theme);
        let rows: Vec<Line> = rows.into_iter().map(Line::raw).collect();
        frame.render_widget(Paragraph::new(rows).style(theme.dim()), area);
        hits.add(
            area,
            Target::Field {
                row: TASK,
                limit: columns,
            },
        );
    }

    fn reasons(&self, columns: usize) -> Vec<String> {
        let problem = self.problem.as_ref();
        let why = problem.map(|problem| &*problem.why).or(self.why_not());
        let rows = why.map_or_else(Vec::new, |why| wrap(&clean(why), columns));
        let Some((problem, command)) = problem.and_then(|x| Some((x, x.command.as_ref()?))) else {
            return cut_rows(rows, MOST_REASONS, columns);
        };
        // All of it, for those who can't copy it. So it comes before the rest, which is cut
        // first.
        let command = wrap(&clean(command), columns);
        let more = Some(clean(&problem.more)).filter(|more| !more.is_empty());
        let more = more.map_or_else(Vec::new, |more| wrap(&more, columns));
        rows.into_iter().chain(command).chain(more).collect()
    }

    fn hints(&self, is_waiting: bool) -> Vec<Hint> {
        let key = |keys: &str, what, code| Hint::new(keys, what, Target::key(code));
        let with_ctrl = |letter: char, what| {
            let event = KeyEvent::new(KeyCode::Char(letter), KeyModifiers::CONTROL);
            Hint::new(format!("Ctrl+{letter}"), what, Target::Key(event))
        };
        if is_waiting {
            return vec![key("Esc", "Close", KeyCode::Esc)];
        }
        let is_choice = matches!(self.focus, Row::Repo | Row::Agent | Row::How | Row::Move);
        let start = self.why_not().is_none().then(|| with_ctrl('s', "Start"));
        let problem = self.problem.as_ref();
        let has_command = problem.is_some_and(|problem| problem.command.is_some());
        let others = [
            has_command.then(|| with_ctrl('y', "Copy command")),
            Some(key("Tab", "Next", KeyCode::Tab)),
            is_choice.then(|| key("\u{2192}", "Change", KeyCode::Right)),
            (!self.is_alone).then(|| with_ctrl('e', "Editor")),
            Some(key("Esc", "Cancel", KeyCode::Esc)),
        ];
        start
            .into_iter()
            .chain(others.into_iter().flatten())
            .collect()
    }
}

/// With the first and the last visible row and the number of all, if some are hidden.
fn titled(name: &str, visible: usize, [first, last, all]: [usize; 3]) -> String {
    if visible < all {
        format!("{name} (rows {first} to {last} of {all}):")
    } else {
        format!("{name}:")
    }
}

/// An agent with its model, if it has to use one.
fn named(agent: &str, model: Option<&str>) -> String {
    match model {
        Some(model) => clean(&format!("{agent}, model {model}")),
        None => clean(agent),
    }
}

fn title(story: &str) -> String {
    format!("Start an agent for {}", clean(story))
}

/// Before anything is known about the story.
pub(in crate::ui) fn draw_waiting(
    frame: &mut Frame,
    body: Rect,
    theme: Theme,
    hits: &Hits,
    (story, text): (&str, &str),
) {
    let inside = draw_frame(frame, body, theme, &title(story));
    hits.add(inside, Target::Pane(Pane::Dialog));
    draw_alone(frame, inside, hits, (text, theme.active()), theme);
}

/// Only a text and the way out.
fn draw_alone(
    frame: &mut Frame,
    inside: Rect,
    hits: &Hits,
    (text, style): (&str, Style),
    theme: Theme,
) {
    frame.render_widget(Line::styled(text.to_string(), style), inside);
    let close = [Hint::new("Esc", "Close", Target::key(KeyCode::Esc))];
    if let Some(row) = inside.rows().next_back() {
        let line: Line = close.iter().flat_map(|hint| hint.draw(theme)).collect();
        frame.render_widget(line, row);
        place(hits, row, &close);
    }
}

fn indented(area: Rect) -> Rect {
    Rect {
        x: area.x + 1,
        width: area.width.saturating_sub(1),
        ..area
    }
}

fn small(number: usize) -> u16 {
    u16::try_from(number).unwrap_or(0)
}
