//! The works of agents that build stories by themselves, and their order.

use std::cmp::Reverse;

use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use super::list::{Entry, ListState};
use super::table::{Column, Group, Table};
use super::words::{Mark, age, notice, story_title, work_mark};
use super::{Screen, View};
use crate::domain::work::{Phase, WorkId, WorkRequest, WorkView};
use crate::domain::{Action, ItemRef, Snapshot};
use crate::protocol::ToEngine;
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::hits::{Pane, Spot};
use crate::ui::text::{clean, fit};
use crate::ui::theme::Theme;

const COLUMNS: [Column; 6] = [
    Column::Left,
    Column::Left,
    Column::Title,
    Column::Left,
    Column::Left,
    Column::Right,
];
const NONE: &str = "No agent builds a story by itself.";
const NONE_IN_DEMO: &str = "In a demo, no agent builds a story by itself.";
pub(in crate::ui) const UNKNOWN: &str = "It isn't known yet what agents do by themselves.";
/// For the question and an empty row above it.
const FOOT: u16 = 2;

const HAS_NO_PLACE: &str = "Only what waits to begin has a place to change.";
const IS_FIRST: &str = "It is the first one already.";
const IS_LAST: &str = "It is the last one already.";

pub(super) fn screen() -> Box<dyn Screen> {
    Box::new(Queue {
        list: ListState::new(),
        notice: None,
    })
}

/// The keys for a work, and which of them do something now.
pub(super) fn keys_for(work: &WorkView) -> [(Cmd, bool); 4] {
    [
        (Cmd::Approve, work.can_go_on()),
        (Cmd::Answer, work.can_be_told()),
        (Cmd::Stop, !work.phase.is_over()),
        (Cmd::Rerun, work.can_check_again()),
    ]
}

struct Queue {
    list: ListState<WorkId>,
    notice: Option<String>,
}

struct Row<'a> {
    work: &'a WorkView,
    story: String,
    title: String,
    repo: String,
}

impl Entry for Row<'_> {
    type Id = WorkId;

    fn id(&self) -> WorkId {
        self.work.id
    }

    fn spot(&self) -> Spot {
        Spot::Item(ItemRef::Work(self.work.id))
    }

    fn texts(&self) -> Vec<&str> {
        let mark = work_mark(self.work, Theme::default());
        vec![&self.story, &self.title, &self.repo, mark.word]
    }
}

impl<'a> Row<'a> {
    fn new(work: &'a WorkView, s: &Snapshot) -> Self {
        // Another site can have a story with the same key.
        let is_here = s.is_same_site(work.account.as_ref());
        let mut stories = s.stories.iter().filter(|_| is_here);
        let story = stories.find(|story| story.key == work.story);
        Self {
            work,
            story: clean(&s.story_of_work(work)),
            title: story.map_or_else(|| clean(&work.branch), story_title),
            repo: clean(&work.repo),
        }
    }

    /// What it asks or why it doesn't go on.
    fn remark(&self) -> Option<String> {
        let work = self.work;
        if work.phase.is_over() {
            return work.left.as_ref().map(|left| clean(&left.to_string()));
        }
        let hold = || work.hold.as_ref().map(ToString::to_string);
        let wait = || work.wait.as_ref().map(|wait| wait.why.to_string());
        let text = work.trouble.clone().or_else(hold).or_else(wait)?;
        Some(clean(&text)).filter(|text| !text.trim().is_empty())
    }
}

impl Screen for Queue {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let s = view.snapshot;
        let groups = groups(s);
        self.update(s);
        let current = self.list.current();
        let mut rows = groups.iter().flat_map(|group| &group.entries);
        let row = rows.find(|row| Some(row.work.id) == current);
        let remark = row.and_then(Row::remark);
        let foot = if remark.is_some() { FOOT } else { 0 };
        let list = Rect {
            height: area.height.saturating_sub(foot),
            ..area
        };
        let empty = match &s.works {
            _ if s.demo => NONE_IN_DEMO,
            None => UNKNOWN,
            Some(_) => NONE,
        };
        let has_none = groups.iter().all(|group| group.entries.is_empty());
        let table = Table {
            list: &self.list,
            groups: &groups,
            columns: &COLUMNS,
            empty: has_none.then_some(empty),
            wraps: false,
        };
        table.draw(frame, list, view, |row| cells(row, view.now, view.theme));
        if let (Some(remark), Some(last)) = (remark, area.rows().next_back()) {
            let remark = fit(&remark, usize::from(last.width));
            frame.render_widget(Line::styled(remark, view.theme.warning()), last);
        }
    }

    fn on_cmd(&mut self, cmd: Cmd, snapshot: &Snapshot) -> Vec<Effect> {
        self.update(snapshot);
        self.notice = None;
        if matches!(cmd, Cmd::RankDown | Cmd::RankUp) {
            match self.moved(cmd, snapshot) {
                Ok(request) => {
                    let request = Box::new(request);
                    // The app gives it its number.
                    return vec![Effect::Send(ToEngine::Work { id: 0, request })];
                }
                Err(why) => self.notice = Some(why.into()),
            }
        } else if !self.list.on_cmd(cmd) {
            self.notice = notice(cmd, self.list.is_filtered());
        }
        Vec::new()
    }

    fn plan(&self, _: Cmd, _: &Snapshot) -> Option<Action> {
        None
    }

    fn available(&self, snapshot: &Snapshot) -> Vec<Cmd> {
        self.update(snapshot);
        let current = self.list.current();
        let mut works = snapshot.works.iter().flatten();
        let work = works.find(|work| Some(work.id) == current);
        // What an answer is about has no room here.
        let own = work.into_iter().flat_map(keys_for);
        let own = own.filter(|(cmd, works)| *works && *cmd != Cmd::Answer);
        let own = own.map(|(cmd, _)| cmd);
        let moves = [Cmd::RankDown, Cmd::RankUp];
        let moves = moves
            .into_iter()
            .filter(|cmd| self.moved(*cmd, snapshot).is_ok());
        own.chain(moves).chain(self.list.hints()).collect()
    }

    fn set_filter(&mut self, filter: &str) {
        self.list.set_filter(filter);
    }

    fn select(&mut self, spot: &Spot, snapshot: &Snapshot) -> bool {
        self.update(snapshot);
        matches!(spot, Spot::Item(ItemRef::Work(id)) if self.list.go_to(id))
    }

    fn wheel(&mut self, _: &Pane, lines: isize, _: &Snapshot) {
        self.list.turn_wheel(lines);
    }

    fn current(&self, snapshot: &Snapshot) -> Option<ItemRef> {
        self.update(snapshot);
        self.list.current().map(ItemRef::Work)
    }

    fn work(&self, snapshot: &Snapshot) -> Option<WorkId> {
        self.update(snapshot);
        self.list.current()
    }

    fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }
}

impl Queue {
    fn update(&self, snapshot: &Snapshot) {
        let groups = groups(snapshot);
        self.list.update(groups.iter().flat_map(|g| &g.entries));
    }

    /// Takes the work under the cursor past the next one that the list shows. The error is
    /// what to tell the user.
    fn moved(&self, cmd: Cmd, s: &Snapshot) -> Result<WorkRequest, &'static str> {
        let rows: Vec<Row> = waiting(s)
            .into_iter()
            .map(|work| Row::new(work, s))
            .collect();
        let shown: Vec<&Row> = rows.iter().filter(|row| self.list.matches(*row)).collect();
        let current = self.list.current();
        let index = shown.iter().position(|row| Some(row.work.id) == current);
        let index = index.ok_or(HAS_NO_PLACE)?;
        let (other, why) = match cmd {
            Cmd::RankUp => (index.checked_sub(1), IS_FIRST),
            _ => (Some(index + 1), IS_LAST),
        };
        let other = other.and_then(|other| shown.get(other)).ok_or(why)?;
        Ok(WorkRequest::Move {
            work: shown[index].work.id,
            place: other.work.place.ok_or(HAS_NO_PLACE)?,
        })
    }
}

fn cells(row: &Row, now: Timestamp, theme: Theme) -> Vec<Span<'static>> {
    let Mark {
        symbol,
        word,
        style,
    } = work_mark(row.work, theme);
    vec![
        Span::styled(symbol, style),
        Span::raw(row.story.clone()),
        Span::raw(row.title.clone()),
        Span::styled(row.repo.clone(), theme.dim()),
        Span::styled(word, style),
        Span::styled(age(now, row.work.since), theme.dim()),
    ]
}

/// Those that begin by themselves, the next one first.
fn waiting(s: &Snapshot) -> Vec<&WorkView> {
    let works = s.works.iter().flatten();
    let waits = |work: &&WorkView| work.waits_to_begin() && !work.needs_user();
    let mut works: Vec<_> = works.filter(waits).collect();
    works.sort_by_key(|work| (work.place.is_none(), work.place));
    works
}

fn groups(s: &Snapshot) -> Vec<Group<Row<'_>>> {
    let works = || s.works.iter().flatten();
    let goes_on = |work: &&WorkView| !work.needs_user() && !work.phase.is_over();
    let at_work =
        |work: &&WorkView| goes_on(work) && matches!(work.phase, Phase::Doing(_) | Phase::Checking);
    let with_team = |work: &&WorkView| goes_on(work) && work.phase == Phase::WithTeam;
    let mut ended: Vec<_> = works().filter(|work| work.phase.is_over()).collect();
    ended.sort_by_key(|work| Reverse(work.since));
    let needs_user = works().filter(|work| work.needs_user()).collect();
    vec![
        group(s, "Needs you", "Nothing waits for you.", needs_user),
        group(
            s,
            "At work",
            "No agent is at work.",
            works().filter(at_work).collect(),
        ),
        group(s, "Waits to begin", "Nothing waits to begin.", waiting(s)),
        group(
            s,
            "With the team",
            "The team has nothing to look at.",
            works().filter(with_team).collect(),
        ),
        group(s, "Ended", "Nothing has ended yet.", ended),
    ]
}

fn group<'a>(
    s: &Snapshot,
    name: &str,
    empty: &'static str,
    works: Vec<&'a WorkView>,
) -> Group<Row<'a>> {
    Group {
        name: name.into(),
        note: works.len().to_string(),
        entries: works.into_iter().map(|work| Row::new(work, s)).collect(),
        empty,
    }
}
