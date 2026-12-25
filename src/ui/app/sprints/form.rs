//! The box that asks for all that a sprint needs, one thing after another.

use crossterm::event::{KeyCode, KeyEvent};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;

use super::words::{self, Named};
use crate::domain::{Choice, Sprint, SprintFacts, SprintReport, SprintRequest, is_same_name};
use crate::ui::app::choices::list::List;
use crate::ui::app::choices::page::{Asks, Entry, Page};
use crate::ui::app::hints::{Hint, place};
use crate::ui::app::questions::{INNER, draw_box};
use crate::ui::app::shown::Shown;
use crate::ui::hits::{Hits, Pane, Target};
use crate::ui::screens::sprint_name::THE_BACKLOG;
use crate::ui::text::wrap;
use crate::ui::theme::Theme;

/// The ID of the backlog among the places for open stories. Sprints have numbers.
const BACKLOG: &str = "backlog";
const USUAL_DAYS: i64 = 14;
const NO_DATE: &str = "Write the day like 2026-01-31.";
const TOO_FAR: &str = "That day is too far away.";
const OVER: &str = "That day is already over.";
const TOO_EARLY: &str = "The last day has to be after the first one.";
const OTHER_NAME: &str = "That isn't the name of the sprint.";
const OTHER_ID: &str = "That isn't the name with the ID of the sprint.";

#[derive(Debug)]
pub(in crate::ui::app) struct SprintBox {
    title: String,
    what: What,
    pages: Vec<Page>,
    /// What is typed on the pages before the open one.
    answers: Vec<String>,
    waits_for: Option<Waiting>,
    shown: Shown,
}

/// What the pages are for.
#[derive(Debug)]
enum What {
    /// The engine has to say first how things are.
    Look,
    Create,
    Start(SprintFacts),
    Complete(SprintReport, Named),
}

#[derive(Debug)]
struct Waiting {
    ask: u64,
    text: String,
    /// What was sent, for the case that the engine wants a yes.
    request: SprintRequest,
}

pub(super) enum Wish {
    Nothing,
    Close,
    Send(Box<SprintRequest>),
}

impl SprintBox {
    fn new(title: String, what: What, pages: Vec<Page>) -> Self {
        Self {
            title,
            what,
            pages,
            answers: Vec::new(),
            waits_for: None,
            shown: Shown::default(),
        }
    }

    pub fn look(title: String) -> Self {
        Self::new(title, What::Look, Vec::new())
    }

    pub fn create(name: &str) -> Self {
        let pages = vec![
            page(words::NEW_NAME, Entry::filled(name)),
            page(words::GOAL, Entry::optional("")),
        ];
        Self::new("Create a sprint".into(), What::Create, pages)
    }

    /// `active` are the names of the sprints that are active already.
    pub fn start(
        title: String,
        sprint: SprintFacts,
        active: &[String],
        today: Date,
        zone: &TimeZone,
    ) -> Self {
        let day = |at: Option<Timestamp>| at.map(|at| zone.to_datetime(at).date());
        let first = day(sprint.starts).unwrap_or(today).max(today);
        let planned = day(sprint.ends).filter(|last| *last > first);
        let last = planned.or_else(|| first.checked_add(jiff::Span::new().days(USUAL_DAYS)).ok());
        let pages = vec![
            page(
                &words::first_day(&sprint.name, active),
                Entry::filled(&first.to_string()),
            ),
            page(
                words::LAST_DAY,
                Entry::filled(&last.map(|day| day.to_string()).unwrap_or_default()),
            ),
            page(words::GOAL, Entry::optional(&sprint.goal)),
        ];
        Self::new(title, What::Start(sprint), pages)
    }

    /// `sprints` are those of the board, where the open stories can go.
    pub fn complete(report: SprintReport, sprints: &[Sprint]) -> Self {
        let name = Named::new(report.sprint.id, &report.sprint.name, sprints);
        let mut pages = Vec::new();
        let places = List::new(places(sprints, report.sprint.id));
        if let Some(places) = places.filter(|_| !report.open.is_empty()) {
            pages.push(page(
                &words::where_to(report.open.len()),
                Entry::List(places),
            ));
        }
        pages.push(page(&words::type_name(&name), Entry::text()));
        Self::new(name.complete(), What::Complete(report, name), pages)
    }

    pub fn waits_for(&self) -> Option<u64> {
        self.waits_for.as_ref().map(|waiting| waiting.ask)
    }

    pub fn wait(&mut self, ask: u64, text: String, request: SprintRequest) {
        self.waits_for = Some(Waiting { ask, text, request });
        self.shown = Shown::default();
    }

    /// Back to the first page, with everything that was typed. Returns what was
    /// sent.
    pub fn stop_waiting(&mut self) -> Option<SprintRequest> {
        self.answers.clear();
        let pages = std::mem::take(&mut self.pages);
        self.pages = pages.into_iter().map(Page::again).collect();
        self.waits_for.take().map(|waiting| waiting.request)
    }

    /// `false` if there is nothing to correct here.
    pub fn say_problem(&mut self, why: &str) -> bool {
        let Some(Entry::Text { problem, .. }) = self.page_mut().map(|page| &mut page.entry) else {
            return false;
        };
        *problem = Some(why.into());
        true
    }

    fn page(&self) -> Option<&Page> {
        self.pages.get(self.answers.len())
    }

    fn page_mut(&mut self) -> Option<&mut Page> {
        self.pages.get_mut(self.answers.len())
    }

    /// What is shown now, unless it waits for the engine.
    fn seen_entry(&mut self) -> Option<&mut Entry> {
        if self.waits_for.is_some() {
            return None;
        }
        let page = self.page_mut().filter(|page| page.shown.was_drawn())?;
        Some(&mut page.entry)
    }

    pub fn takes_answers(&self, now: Timestamp) -> bool {
        match self.page().filter(|_| self.waits_for.is_none()) {
            Some(page) => page.shown.takes_answers(now),
            None => self.shown.takes_answers(now),
        }
    }

    pub(super) fn on_key(&mut self, event: KeyEvent, now: Timestamp, zone: &TimeZone) -> Wish {
        if event.code == KeyCode::Esc {
            return Wish::Close;
        }
        let is_early = !self.takes_answers(now);
        let Some(entry) = self.seen_entry() else {
            return Wish::Nothing;
        };
        if entry.is_answer(event) && is_early {
            return Wish::Nothing;
        }
        let Some(answer) = entry.on_key(event) else {
            return Wish::Nothing;
        };
        if let Err(why) = self.check(&answer, now, zone) {
            self.say_problem(why);
            return Wish::Nothing;
        }
        self.answers.push(answer);
        if self.answers.len() < self.pages.len() {
            return Wish::Nothing;
        }
        let request = self.request(now, zone);
        request.map_or(Wish::Nothing, |request| Wish::Send(Box::new(request)))
    }

    fn check(&self, answer: &str, now: Timestamp, zone: &TimeZone) -> Result<(), &'static str> {
        match (&self.what, &self.answers[..]) {
            (What::Start(_), []) => start_of(day(answer)?, zone).map(drop),
            (What::Start(_), [first]) => {
                let last = day(answer)?;
                if last <= day(first)? {
                    return Err(TOO_EARLY);
                }
                // The whole team would see it, and a wrong year is easy to type.
                if last < zone.to_datetime(now).date() {
                    return Err(OVER);
                }
                end_of(last, zone).map(drop)
            }
            (What::Complete(_, name), before) => {
                let is_name = before.len() + 1 == self.pages.len();
                if is_name && !is_same_name(answer, &name.to_type()) {
                    return Err(if name.needs_id() {
                        OTHER_ID
                    } else {
                        OTHER_NAME
                    });
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn request(&self, now: Timestamp, zone: &TimeZone) -> Option<SprintRequest> {
        match (&self.what, &self.answers[..]) {
            (What::Create, [name, goal]) => Some(SprintRequest::Create {
                name: name.clone(),
                goal: goal.clone(),
            }),
            (What::Start(sprint), [first, last, goal]) => {
                let (first, last) = (day(first).ok()?, day(last).ok()?);
                let is_today = zone.to_datetime(now).date() == first;
                let starts = start_of(first, zone).ok()?;
                // The box shows a goal of several lines as one, which changes nothing.
                let is_same = goal.split_whitespace().eq(sprint.goal.split_whitespace());
                let goal = if is_same { &sprint.goal } else { goal };
                Some(SprintRequest::Start {
                    seen: sprint.clone(),
                    goal: goal.clone(),
                    starts: if is_today { now } else { starts },
                    ends: end_of(last, zone).ok()?,
                    agreed: None,
                })
            }
            (What::Complete(report, name), [places @ .., typed]) => Some(SprintRequest::Complete {
                seen: report.clone(),
                to: places.first().and_then(|place| place.parse().ok()),
                typed: name.typed_name(typed),
            }),
            _ => None,
        }
    }

    pub fn on_paste(&mut self, text: &str) {
        if let Some(Entry::Text { input, problem, .. }) = self.seen_entry() {
            input.insert(text);
            *problem = None;
        }
    }

    pub fn select(&mut self, id: &str) -> bool {
        match self.seen_entry() {
            Some(Entry::List(list)) => list.select(id),
            _ => false,
        }
    }

    pub fn point(&mut self, text: &str, limit: usize, column: usize) {
        if let Some(Entry::Text { input, .. }) = self.seen_entry() {
            input.point(text, limit, column);
        }
    }

    pub fn draw(&self, frame: &mut Frame, body: Rect, theme: Theme, now: Timestamp, hits: &Hits) {
        let page = self.page().filter(|_| self.waits_for.is_none());
        let Some(page) = page else {
            return self.draw_waiting(frame, body, theme, now, hits);
        };
        page.shown.note(now);
        let title = match self.pages.len() {
            1 => self.title.clone(),
            all => format!("{} ({} of {all})", self.title, self.answers.len() + 1),
        };
        let hints = page.entry.hints(false);
        let inside = page.draw(frame, body, theme, &title, &hints);
        page.place(hits, body, inside, &hints);
    }

    fn draw_waiting(
        &self,
        frame: &mut Frame,
        body: Rect,
        theme: Theme,
        now: Timestamp,
        hits: &Hits,
    ) {
        self.shown.note(now);
        let text = self.waits_for.as_ref().map_or("", |waiting| &waiting.text);
        let mut lines: Vec<Line> = wrap(text, INNER).into_iter().map(Line::raw).collect();
        let close = [Hint::new("Esc", "Close", Target::key(KeyCode::Esc))];
        lines.push(Line::default());
        lines.push(close.iter().flat_map(|hint| hint.draw(theme)).collect());
        let inside = draw_box(frame, body, theme, &self.title, "", lines);
        hits.add(inside, Target::Pane(Pane::Dialog));
        if let Some(row) = inside.rows().next_back() {
            place(hits, row, &close);
        }
    }
}

fn page(question: &str, entry: Entry) -> Page {
    // The box has its own title, and knows itself what each page is for.
    Page::new(Asks::Way, "", question, entry)
}

fn day(text: &str) -> Result<Date, &'static str> {
    text.trim().parse().map_err(|_| NO_DATE)
}

fn start_of(first: Date, zone: &TimeZone) -> Result<Timestamp, &'static str> {
    let starts = zone.to_timestamp(first.at(0, 0, 0, 0));
    starts.map_err(|_| TOO_FAR)
}

/// Noon is the same day in nearly every other time zone.
fn end_of(last: Date, zone: &TimeZone) -> Result<Timestamp, &'static str> {
    let ends = zone.to_timestamp(last.at(12, 0, 0, 0));
    ends.map_err(|_| TOO_FAR)
}

/// The sprint after this one is the usual place, and the backlog the last resort.
fn places(sprints: &[Sprint], ends: u64) -> Vec<Choice> {
    let others = sprints.iter().filter(|sprint| sprint.id != ends);
    let (active, future): (Vec<&Sprint>, Vec<_>) = others.partition(|sprint| sprint.active);
    let choice = |sprint: &Sprint| Choice {
        via: sprint.id.to_string(),
        label: Named::new(sprint.id, &sprint.name, sprints).entry(),
    };
    let backlog = Choice {
        via: BACKLOG.into(),
        label: THE_BACKLOG.into(),
    };
    let sprints = future.into_iter().chain(active).map(choice);
    sprints.chain([backlog]).collect()
}
