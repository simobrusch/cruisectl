//! Draws the panes: each with a title, a line between them, and the tabs above.
//! A pane alone looks like any other screen.

use ratatui::Frame;
use ratatui::layout::{Margin, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear};

use super::App;
use super::pane_frame::Head;
use super::pane_notes::below;
use crate::ui::Cmd;
use crate::ui::hits::Target;
use crate::ui::layout::{Flow, PaneId, Placed, Shows, Tab};
use crate::ui::pane::look::draw_head;
use crate::ui::screens::{View, needs_user};
use crate::ui::text::{clean, fit, width};

/// What a tab may take of the line with the tabs.
const TAB: usize = 32;

/// What the last frame showed in a pane, for [`Scene`](super::Scene).
#[derive(Debug, PartialEq)]
pub(super) struct Part {
    pane: PaneId,
    area: Rect,
    shows: Option<Shows>,
}

impl App {
    /// `None` on the other screens.
    pub(super) fn parts(&self) -> Option<Vec<Part>> {
        let layout = self.panes.is_shown.then(|| self.panes.layout())?;
        let part = |placed: Placed| Part {
            pane: placed.pane,
            area: placed.area,
            shows: self.panes.tabs.shows(placed.pane).cloned(),
        };
        Some(layout.panes.into_iter().map(part).collect())
    }

    /// `area` is all between the hints and the message line.
    pub(super) fn draw_panes(&self, frame: &mut Frame, area: Rect, view: Option<&View>) {
        self.panes.area.set(area);
        if let (Some(line), _) = self.panes.areas(&self.panes.tabs) {
            self.draw_pane_tabs(frame, line);
        }
        let layout = self.panes.layout();
        for border in layout.borders {
            let (symbol, area) = (symbol(border.flow), border.area);
            for place in area.positions() {
                frame.buffer_mut()[place]
                    .set_symbol(symbol)
                    .set_style(self.theme.dim());
            }
            self.hits.add(area, Target::Border(border));
        }
        // The list is the same in all panes, and remembers the last drawing.
        let focused = self.panes.focused();
        let (last, others): (Vec<_>, Vec<_>) =
            layout.panes.into_iter().partition(|x| x.pane == focused);
        for placed in others.into_iter().chain(last) {
            self.draw_placed(frame, &placed, view);
        }
        self.draw_landing(frame);
    }

    fn draw_placed(&self, frame: &mut Frame, placed: &Placed, view: Option<&View>) {
        let pane = placed.pane;
        if let Some(title) = placed.title {
            let parts = self.title_of(pane, title.width);
            draw_head(frame.buffer_mut(), title, self.theme, parts);
            if !self.panes.is_alone() {
                self.hits.add(title, Target::Title(pane));
            }
        }
        let is_focused = pane == self.panes.focused();
        if self.story_in(pane).is_none() {
            if let Some(terminal) = self.panes.terminal_in(pane) {
                if let Some(session) = terminal.session() {
                    self.draw_notes(frame, placed, session);
                }
                if !self.panes.is_alone() {
                    self.hits.add(below(placed), Target::Title(pane));
                }
                return self.draw_pane(frame, placed.inner, terminal, is_focused);
            }
            if self.panes.session_in(pane).is_some() {
                return self.draw_waiting(frame, placed.inner);
            }
        }
        let area = placed.inner.inner(Margin::new(1, 0));
        match (self.story_in(pane), view) {
            (Some(detail), Some(view)) => detail.draw(frame, area, view, &self.switch_keys()),
            _ if self.panes.awaited.contains(&pane) => frame.render_widget("Loading...", area),
            _ => self.draw_page(frame, area, view),
        }
    }

    /// Who is there, how it is, and whether it needs the user.
    fn title_of(&self, pane: PaneId, room: u16) -> Vec<Span<'static>> {
        let terminal = self.panes.terminal_in(pane);
        let terminal = terminal.filter(|_| self.story_in(pane).is_none());
        let is_alone = self.panes.is_alone();
        if is_alone && terminal.is_none() {
            return Vec::new();
        }
        let head = Head {
            is_focused: pane == self.panes.focused(),
            is_alone,
            is_narrow: room < 60,
            hidden: self.place_among_hidden(pane),
        };
        if let Some(terminal) = terminal {
            return self.head_of(terminal, &head);
        }
        let mut parts = self.first_parts(&head, None);
        parts.push(Span::styled(self.pane_name(pane), self.theme.title()));
        parts
    }

    /// The number of the pane and of all panes, if some are out of view.
    fn place_among_hidden(&self, pane: PaneId) -> Option<(usize, usize)> {
        let all = self.panes.tabs.current().root().panes();
        let place = all.iter().position(|other| *other == pane)?;
        let is_hidden = self.panes.visible().len() < all.len();
        is_hidden.then_some((place + 1, all.len()))
    }

    /// What the user calls the contents of a pane.
    pub(super) fn pane_name(&self, pane: PaneId) -> String {
        if let Some(detail) = self.story_in(pane) {
            return detail.name();
        }
        if let Some(session) = self.panes.session_in(pane) {
            return self.name_of(session);
        }
        match self.panes.tabs.shows(pane) {
            _ if self.panes.terminal_in(pane).is_some() => "new shell".into(),
            Some(Shows::Item(_)) => "a story".into(),
            _ => "Sessions".into(),
        }
    }

    fn draw_pane_tabs(&self, frame: &mut Frame, line: Rect) {
        let open = self.panes.tabs.position();
        let tabs = self.panes.tabs.list().iter().enumerate();
        let names: Vec<_> = tabs.map(|(index, tab)| self.tab_name(index, tab)).collect();
        let all = |from: usize| -> usize { names[from..=open].iter().map(|x| width(x)).sum() };
        let first = (0..=open).find(|from| all(*from) <= usize::from(line.width));
        let first = first.unwrap_or(open);
        let shown = names.iter().enumerate().skip(first);
        let targets = shown
            .clone()
            .map(|(index, name)| (width(name), Some(Target::PaneTab(index))));
        self.hits.add_row(line, targets);
        let spans = shown.map(|(index, name)| {
            let is_open = index == open;
            let style = if is_open {
                self.theme.selected()
            } else {
                self.theme.dim()
            };
            Span::styled(name.clone(), style)
        });
        frame.render_widget(spans.collect::<Line>(), line);
    }

    fn tab_name(&self, index: usize, tab: &Tab) -> String {
        let panes = tab.root().panes();
        let wants_user = panes.iter().any(|pane| {
            let session = self.panes.session_in(*pane);
            let state = session.and_then(|id| Some(self.session_name(id)?.1));
            state.is_some_and(needs_user)
        });
        let mark = if wants_user { " ? needs you" } else { "" };
        let more = match panes.len() {
            1 => String::new(),
            count => format!(" +{}", count - 1),
        };
        let own = match tab.name() {
            "" => {
                let pane = tab.focused();
                let session = self.panes.session_in(pane);
                let session = session.filter(|_| self.story_in(pane).is_none());
                session.map_or_else(|| self.pane_name(pane), |id| self.short_name(id))
            }
            name => clean(name),
        };
        let rest = width(mark) + width(&more) + 6;
        let own = fit(&own, TAB.saturating_sub(rest));
        format!(" {} {own}{more}{mark} ", index + 1)
    }

    /// Where something that the mouse holds would land.
    fn draw_landing(&self, frame: &mut Frame) {
        let Some(area) = self.landing().and_then(|landing| landing.area) else {
            return;
        };
        frame.render_widget(Clear, area);
        let block = Block::bordered()
            .border_type(BorderType::Double)
            .border_style(self.theme.key())
            .title(Span::styled(" Here ", self.theme.selected()));
        frame.render_widget(block, area);
    }

    /// For the pull requests of a story.
    pub(super) fn switch_keys(&self) -> Vec<(String, Cmd)> {
        let keys = [Cmd::MoveLeft, Cmd::MoveRight].into_iter();
        keys.filter_map(|cmd| Some((self.keys_for(cmd)?, cmd)))
            .collect()
    }
}

fn symbol(flow: Flow) -> &'static str {
    match flow {
        Flow::Row => "│",
        Flow::Column => "─",
    }
}
