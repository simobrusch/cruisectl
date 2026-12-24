//! Everything that was done, newest first.

use jiff::Timestamp;
use jiff::civil::Date;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Span;

use super::list::{Entry, ListState};
use super::table::{Column, Group, Table};
use super::words::notice;
use super::{Screen, View};
use crate::domain::{Action, Actor, DeedId, ItemRef, LogEntry, Snapshot, Stage};
use crate::ui::Cmd;
use crate::ui::app::Effect;
use crate::ui::hits::{Pane, Spot};
use crate::ui::text::clean;

const COLUMNS: [Column; 5] = [
    Column::Left,
    Column::Left,
    Column::Title,
    Column::Left,
    Column::Left,
];
const EMPTY: &str = "Nothing here yet. Everything you and your agents do shows up here.";

pub(super) fn screen() -> Box<dyn Screen> {
    Box::new(Log {
        list: ListState::following_first(),
        notice: None,
    })
}

/// Old entries have no ID of their own. This is their time, which a result does
/// not change, and how many older ones have the same time.
type EntryId = (Timestamp, usize);

struct Log {
    list: ListState<EntryId>,
    notice: Option<String>,
}

struct Row<'a> {
    id: EntryId,
    entry: &'a LogEntry,
}

impl Entry for Row<'_> {
    type Id = EntryId;

    fn id(&self) -> EntryId {
        self.id
    }

    fn spot(&self) -> Spot {
        Spot::Entry(self.id.0, self.id.1)
    }

    fn texts(&self) -> Vec<&str> {
        let entry = self.entry;
        let texts = [actor(&entry.actor), &entry.what, result(entry)];
        let others = [&entry.target, &entry.site].into_iter().flatten();
        texts.into_iter().chain(others.map(|x| &**x)).collect()
    }
}

impl Screen for Log {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let table = Table {
            list: &self.list,
            groups: &days(view),
            columns: &COLUMNS,
            empty: Some(EMPTY),
            // Here a long result has its only place.
            wraps: true,
        };
        table.draw(frame, area, view, |row| cells(row, view));
    }

    fn on_cmd(&mut self, cmd: Cmd, snapshot: &Snapshot) -> Vec<Effect> {
        self.list.update(&rows(snapshot));
        let is_done = self.list.on_cmd(cmd);
        self.notice = if is_done {
            None
        } else {
            notice(cmd, self.list.is_filtered())
        };
        Vec::new()
    }

    fn plan(&self, _: Cmd, _: &Snapshot) -> Option<Action> {
        None
    }

    fn available(&self, snapshot: &Snapshot) -> Vec<Cmd> {
        let settle = self.doubt(snapshot).map(|_| Cmd::Approve);
        settle.into_iter().chain(self.list.hints()).collect()
    }

    fn select(&mut self, spot: &Spot, snapshot: &Snapshot) -> bool {
        self.list.update(&rows(snapshot));
        matches!(spot, Spot::Entry(at, older) if self.list.go_to(&(*at, *older)))
    }

    fn wheel(&mut self, _: &Pane, lines: isize, _: &Snapshot) {
        self.list.turn_wheel(lines);
    }

    fn set_filter(&mut self, filter: &str) {
        self.list.set_filter(filter);
    }

    /// The story or pull request that the entry is about.
    fn current(&self, snapshot: &Snapshot) -> Option<ItemRef> {
        let rows = rows(snapshot);
        self.list.update(&rows);
        let id = self.list.current()?;
        let row = rows.into_iter().find(|row| row.id == id)?;
        if row.entry.site.is_some() {
            // The same key can be another story there.
            return None;
        }
        let target = row.entry.target.as_ref()?;
        let story = snapshot.stories.iter().find(|x| x.key.0 == *target);
        let pr = || snapshot.prs.iter().find(|x| x.id.to_string() == *target);
        story
            .map(|story| ItemRef::Story(story.key.clone()))
            .or_else(|| pr().map(|pr| ItemRef::Pr(pr.id.clone())))
    }

    /// The line of a deed has the time at which it was sent last.
    fn doubt(&self, snapshot: &Snapshot) -> Option<DeedId> {
        self.list.update(&rows(snapshot));
        let id = self.list.current()?;
        let mut rows = rows(snapshot).into_iter();
        let entry = rows.find(|row| row.id == id)?.entry;
        let mut doubts = snapshot.doubts.iter();
        let doubt = doubts.find(|doubt| {
            let has_target = entry.target.as_deref() == Some(&doubt.target);
            doubt.at == entry.at && doubt.what == entry.what && has_target
        });
        doubt.map(|doubt| doubt.id.clone())
    }

    fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }
}

/// Newest first. Of entries with the same time, the order of the snapshot
/// counts.
fn rows<'a>(s: &'a Snapshot) -> Vec<Row<'a>> {
    let mut entries: Vec<&'a LogEntry> = s.log.iter().collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.at));
    let older = |index: usize| {
        let at = entries[index].at;
        entries[index + 1..]
            .iter()
            .take_while(|e| e.at == at)
            .count()
    };
    let row = |(index, entry): (usize, &&'a LogEntry)| Row {
        id: (entry.at, older(index)),
        entry,
    };
    entries.iter().enumerate().map(row).collect()
}

/// The entries under the day they happened on.
fn days<'a>(view: &View<'a>) -> Vec<Group<Row<'a>>> {
    let date = |at: Timestamp| at.to_zoned_datetime(view.time_zone.clone()).date();
    let today = date(view.now);
    let mut days: Vec<(Date, Group<Row>)> = Vec::new();
    for row in rows(view.snapshot) {
        let day = date(row.entry.at);
        match days.last_mut().filter(|(last, _)| *last == day) {
            Some((_, group)) => group.entries.push(row),
            None => {
                let group = Group {
                    name: day_name(day, today),
                    note: String::new(),
                    entries: vec![row],
                    empty: "",
                };
                days.push((day, group));
            }
        }
    }
    days.into_iter().map(|(_, group)| group).collect()
}

fn day_name(day: Date, today: Date) -> String {
    if day == today {
        "Today".into()
    } else if today.yesterday().is_ok_and(|yesterday| day == yesterday) {
        "Yesterday".into()
    } else if day.year() == today.year() {
        day.strftime("%a %-d %B").to_string()
    } else {
        day.strftime("%a %-d %B %Y").to_string()
    }
}

fn actor(actor: &Actor) -> &str {
    match actor {
        Actor::Me => "You",
        Actor::Engine => "cruisectl",
        Actor::Agent(name) => name,
    }
}

/// While an action runs, its entry has no result yet.
fn result(entry: &LogEntry) -> &str {
    match entry.stage {
        Stage::Sent => "in progress",
        Stage::Finished => &entry.result,
    }
}

fn cells(row: &Row, view: &View) -> Vec<Span<'static>> {
    let entry = row.entry;
    let result = match &entry.site {
        Some(site) => format!("{} (on {site})", result(entry)),
        None => result(entry).to_string(),
    };
    let time = entry.at.to_zoned_datetime(view.time_zone.clone());
    let dim = view.theme.dim();
    vec![
        Span::styled(time.strftime("%H:%M").to_string(), dim),
        Span::raw(clean(actor(&entry.actor))),
        Span::raw(clean(&entry.what)),
        Span::raw(clean(entry.target.as_deref().unwrap_or_default())),
        Span::styled(clean(&result), dim),
    ]
}
