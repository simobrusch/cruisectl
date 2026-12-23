//! The sessions of coding agents, side by side if there is room.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use uuid::Uuid;

use super::detail::doc::Doc;
use super::detail::frame::with_margin;
use super::detail::pager::Pager;
use super::detail::{Context, agent};
use super::words::{NOTHING_MATCHES, TO_THE_LEFT, TO_THE_RIGHT, notice, session_mark, story_title};
use super::{Screen, View};
use crate::domain::{Action, ItemRef, Session, Snapshot, Story};
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::hits::{Pane as Scrolled, Spot, Target};
use crate::ui::text::{clean, fit, width};
use crate::ui::theme::Theme;

/// The columns of a window of 100, without its margins.
const WIDE: u16 = 98;
/// A pane with the column for its cursor, and the line between two panes.
const PANE: u16 = 48;
const BETWEEN: u16 = 2;
/// The title, the state and an empty row.
const HEAD: u16 = 3;

pub(super) fn screen() -> Box<dyn Screen> {
    Box::new(Agents::default())
}

#[derive(Default)]
struct Agents {
    /// The session that the keys are for, and its place in case it ends.
    chosen: Option<Uuid>,
    index: usize,
    /// Drawing adds one for each pane, so that the wheel knows what is visible.
    pagers: RefCell<HashMap<Uuid, Pager>>,
    filter: String,
    notice: Option<String>,
    /// The columns for text in a pane and the theme, as drawn last.
    drawn: Cell<(usize, Theme)>,
    /// A long output takes a while to prepare.
    prepared: RefCell<HashMap<Uuid, Prepared>>,
}

/// The rows of a session as it was.
struct Prepared {
    session: Session,
    doc: Rc<Doc>,
}

impl Agents {
    /// The output with what the agent asks, in rows.
    fn doc(&self, session: &Session, width: usize, theme: Theme) -> Rc<Doc> {
        let mut prepared = self.prepared.borrow_mut();
        if let Some(Prepared { session: kept, doc }) = prepared.get(&session.id)
            && (doc.width, doc.theme) == (width, theme)
            && kept == session
        {
            return doc.clone();
        }
        let mut doc = Doc::new(width, theme);
        doc.follows = true;
        agent::draw_output(&mut doc, session);
        let doc = Rc::new(doc);
        let kept = Prepared {
            session: session.clone(),
            doc: doc.clone(),
        };
        prepared.insert(session.id, kept);
        doc
    }

    /// The sessions that match the filter, and which of them is chosen.
    fn sessions<'a>(&self, s: &'a Snapshot) -> (Vec<&'a Session>, usize) {
        let filter = self.filter.to_lowercase();
        let matches = |session: &&Session| texts(session, s).to_lowercase().contains(&filter);
        let sessions: Vec<_> = s.sessions.iter().filter(matches).collect();
        let chosen = sessions.iter().position(|x| Some(x.id) == self.chosen);
        let last = sessions.len().saturating_sub(1);
        let index = chosen.unwrap_or(self.index.min(last));
        (sessions, index)
    }

    /// How to get to another pane, if there is one, best in that direction.
    fn to_the_side(&self, cmd: Cmd, s: &Snapshot) -> Option<String> {
        let (sessions, index) = self.sessions(s);
        let left = (index > 0).then_some(TO_THE_LEFT);
        let right = (index + 1 < sessions.len()).then_some(TO_THE_RIGHT);
        let side = match cmd {
            Cmd::MoveLeft => left.or(right),
            _ => right.or(left),
        };
        side.map(String::from)
    }

    fn draw_pane(&self, frame: &mut Frame, area: Rect, session: &Session, pane: &Pane) {
        let text = Rect {
            x: area.x + 1,
            width: area.width.saturating_sub(1),
            ..area
        };
        let context = Context {
            width: usize::from(text.width),
            now: pane.view.now,
            theme: pane.view.theme,
        };
        self.drawn.set((context.width, context.theme));
        let title = fit(&title(session, pane.view.snapshot), context.width);
        let style = if pane.is_highlighted {
            context.theme.selected()
        } else {
            context.theme.title()
        };
        let state = agent::head_line(session, &context);
        for (line, row) in [Line::styled(title, style), state].iter().zip(text.rows()) {
            frame.render_widget(line, row);
        }
        let output = Rect {
            y: area.y + HEAD.min(area.height),
            height: area.height.saturating_sub(HEAD),
            ..area
        };
        let doc = self.doc(session, context.width, context.theme);
        let hits = pane.view.hits;
        hits.add(area, Target::Pane(Scrolled::Session(session.id)));
        hits.add(area, Target::Spot(Spot::Session(session.id)));
        let mut pagers = self.pagers.borrow_mut();
        let pager = pagers.entry(session.id).or_default();
        let visible = pager.draw(frame, output, &doc, (pane.is_chosen, &[]));
        Pager::place(hits, output, &doc, visible, |row, _| {
            Target::Spot(Spot::Output(session.id, row))
        });
    }

    fn draw_footer(&self, frame: &mut Frame, area: Rect, theme: Theme, place: &str) {
        let filter = clean(&self.filter);
        let filter = if filter.is_empty() {
            filter
        } else {
            format!("Filter: {filter}   ")
        };
        let room = usize::from(area.width).saturating_sub(width(place) + 2);
        let left = fit(&format!("{filter}{}", agent::NOTE), room);
        frame.render_widget(Line::styled(left, theme.dim()), area);
        let place = Line::styled(place.to_string(), theme.dim());
        frame.render_widget(place.right_aligned(), area);
    }
}

/// How a pane looks.
struct Pane<'a> {
    view: &'a View<'a>,
    is_chosen: bool,
    /// The title of the chosen pane, if there are others next to it.
    is_highlighted: bool,
}

impl Screen for Agents {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let theme = view.theme;
        let (sessions, chosen) = self.sessions(view.snapshot);
        let Some(footer) = area.rows().next_back() else {
            return;
        };
        if sessions.is_empty() {
            let is_filtered = !view.snapshot.sessions.is_empty();
            let text = if is_filtered {
                NOTHING_MATCHES
            } else {
                "No agent is working yet."
            };
            frame.render_widget(Line::styled(text, theme.dim()), area);
            if is_filtered {
                self.draw_footer(frame, footer, theme, "");
            }
            return;
        }
        let place = format!("{} of {}", chosen + 1, sessions.len());
        self.draw_footer(frame, footer, theme, &place);

        // One row stays empty above the footer.
        let panes = Rect {
            height: area.height.saturating_sub(2),
            ..with_margin(area)
        };
        let areas = pane_areas(panes, area.width >= WIDE, sessions.len());
        let first = (chosen + 1).saturating_sub(areas.len());
        let shown = sessions.iter().enumerate().skip(first);
        for ((index, session), area) in shown.zip(&areas) {
            if index > first {
                let line = Rect::new(area.x - 1, area.y, 1, area.height);
                for row in line.rows() {
                    frame.render_widget(Span::styled("│", theme.dim()), row);
                }
            }
            let pane = Pane {
                view,
                is_chosen: index == chosen,
                is_highlighted: index == chosen && areas.len() > 1,
            };
            self.draw_pane(frame, *area, session, &pane);
        }
    }

    fn on_cmd(&mut self, cmd: Cmd, snapshot: &Snapshot) -> Vec<Effect> {
        let is_filtered = !self.filter.is_empty();
        let step = match cmd {
            Cmd::Back if is_filtered => {
                self.set_filter("");
                return Vec::new();
            }
            Cmd::PaneLeft => -1,
            Cmd::PaneRight => 1,
            // The filter hides everything else, so the next pane is a match.
            Cmd::PreviousMatch if is_filtered => -1,
            Cmd::NextMatch if is_filtered => 1,
            Cmd::MoveDown | Cmd::MoveUp | Cmd::HalfDown | Cmd::HalfUp | Cmd::Top | Cmd::Bottom => 0,
            Cmd::MoveLeft | Cmd::MoveRight => {
                let side = self.to_the_side(cmd, snapshot);
                self.notice = side.or_else(|| notice(Cmd::PaneLeft, is_filtered));
                return Vec::new();
            }
            _ => {
                self.notice = notice(cmd, is_filtered);
                return Vec::new();
            }
        };
        let (sessions, index) = self.sessions(snapshot);
        let last = sessions.len().saturating_sub(1);
        let chosen = index.saturating_add_signed(step).min(last);
        let is_end = chosen == index && matches!(cmd, Cmd::PaneLeft | Cmd::PaneRight);
        if is_end || sessions.is_empty() {
            self.notice = notice(cmd, is_filtered);
        }
        let Some(session) = sessions.get(chosen) else {
            return Vec::new();
        };
        self.chosen = Some(session.id);
        self.index = chosen;
        let is_there = |id: &Uuid| snapshot.sessions.iter().any(|x| x.id == *id);
        self.pagers.get_mut().retain(|id, _| is_there(id));
        self.prepared.get_mut().retain(|id, _| is_there(id));
        let (width, theme) = self.drawn.get();
        let doc = self.doc(session, width, theme);
        let pager = self.pagers.get_mut().entry(session.id).or_default();
        pager.on_cmd(cmd, &doc);
        Vec::new()
    }

    fn plan(&self, _: Cmd, _: &Snapshot) -> Option<Action> {
        None
    }

    fn available(&self, snapshot: &Snapshot) -> Vec<Cmd> {
        let (sessions, index) = self.sessions(snapshot);
        [
            (Cmd::Back, !self.filter.is_empty()),
            (Cmd::Filter, true),
            (Cmd::PaneRight, index + 1 < sessions.len()),
            (Cmd::PaneLeft, index > 0),
        ]
        .into_iter()
        .filter_map(|(cmd, works)| works.then_some(cmd))
        .collect()
    }

    fn select(&mut self, spot: &Spot, snapshot: &Snapshot) -> bool {
        let (Spot::Session(id) | Spot::Output(id, _)) = spot else {
            return false;
        };
        let (sessions, _) = self.sessions(snapshot);
        let Some(index) = sessions.iter().position(|session| session.id == *id) else {
            return false;
        };
        if let Spot::Output(_, row) = spot {
            let (width, theme) = self.drawn.get();
            let doc = self.doc(sessions[index], width, theme);
            let Some(row) = doc.find(row) else {
                return false;
            };
            self.pagers
                .get_mut()
                .entry(*id)
                .or_default()
                .go_to(&doc, row);
        }
        self.chosen = Some(*id);
        self.index = index;
        true
    }

    fn wheel(&mut self, pane: &Scrolled, lines: isize, snapshot: &Snapshot) {
        let Scrolled::Session(id) = pane else {
            return;
        };
        let (sessions, _) = self.sessions(snapshot);
        if let Some(session) = sessions.iter().find(|session| session.id == *id) {
            let (width, theme) = self.drawn.get();
            let doc = self.doc(session, width, theme);
            let pager = self.pagers.get_mut().entry(*id).or_default();
            pager.wheel(&doc, lines);
        }
    }

    fn set_filter(&mut self, filter: &str) {
        self.filter = filter.trim().into();
    }

    /// The story, or its pull request if the story is not known. Of another
    /// site, there is neither.
    fn current(&self, snapshot: &Snapshot) -> Option<ItemRef> {
        let (sessions, index) = self.sessions(snapshot);
        let session = sessions.get(index)?;
        if !snapshot.is_of_site(session) {
            return None;
        }
        let mut prs = snapshot.prs.iter();
        let pr = prs.find(|pr| pr.story.as_ref() == Some(&session.story));
        match (story(session, snapshot), pr) {
            (None, Some(pr)) => Some(ItemRef::Pr(pr.id.clone())),
            _ => Some(ItemRef::Story(session.story.clone())),
        }
    }

    fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }
}

/// As many panes as fit, all equally wide.
fn pane_areas(area: Rect, is_wide: bool, sessions: usize) -> Vec<Rect> {
    let fitting = if is_wide {
        (area.width + BETWEEN) / (PANE + BETWEEN)
    } else {
        1
    };
    let count = fitting
        .min(u16::try_from(sessions).unwrap_or(fitting))
        .max(1);
    let width = (area.width - BETWEEN * (count - 1)) / count;
    let pane = |index| Rect {
        x: area.x + index * (width + BETWEEN),
        width,
        ..area
    };
    (0..count).map(pane).collect()
}

fn story<'a>(session: &Session, s: &'a Snapshot) -> Option<&'a Story> {
    let mut stories = s.stories.iter().filter(|_| s.is_of_site(session));
    stories.find(|story| story.key == session.story)
}

fn title(session: &Session, s: &Snapshot) -> String {
    let title = story(session, s).map_or_else(String::new, story_title);
    let title = format!("{}  {title}", clean(&s.story_of(session)));
    title.trim_end().to_string()
}

/// Everything that the filter looks at.
fn texts(session: &Session, s: &Snapshot) -> String {
    let state = session_mark(&session.state, Theme::default()).word;
    let agent = clean(&session.agent);
    let repo = clean(&session.repo);
    format!("{}\n{agent}\n{state}\n{repo}", title(session, s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::SessionState;

    #[test]
    fn the_rows_of_an_output_are_made_once() {
        let screen = Agents::default();
        let doc = |session: &Session, width| screen.doc(session, width, Theme::default());
        let session = Session {
            id: Uuid::nil(),
            account: None,
            story: crate::domain::StoryKey("CARD-1".into()),
            repo: "shop/api".into(),
            agent: "claude".into(),
            state: SessionState::Working,
            since: jiff::Timestamp::UNIX_EPOCH,
            output: "one\n".into(),
            notes: Vec::new(),
            can_resume: false,
        };

        let first = doc(&session, 40);
        assert!(Rc::ptr_eq(&first, &doc(&session.clone(), 40)));
        assert!(!Rc::ptr_eq(&first, &doc(&session, 41)));
        let longer = Session {
            output: "one\ntwo\n".into(),
            ..session
        };
        assert_eq!(doc(&longer, 41).rows.len(), 2);
    }
}
