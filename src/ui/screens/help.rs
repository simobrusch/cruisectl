//! All keys and commands, in as many columns as fit.

use std::cell::Cell;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use crate::domain::BoardKind;
use crate::ui::Cmd;
use crate::ui::hits::{Hits, Pane, Target};
use crate::ui::key::display;
use crate::ui::keymap::{Action, KeyMap};
use crate::ui::text::{pad, width};
use crate::ui::theme::Theme;

/// Every usable command. A test compares this with the known commands.
const COMMANDS: &[(&str, &str)] = &[
    (":work", "Open My work"),
    (":board", "Open the board"),
    (":backlog", "Open the backlog"),
    (":pipelines", "Open the pipelines"),
    (":agents", "Open the agents and shells"),
    (":shell", "Open a shell"),
    (":link", "Link a PR to a story"),
    (":log", "Open the log"),
    (":new", "Write a new story"),
    (":log-time", "Log time on the story"),
    (":unsent", "Not in Jira yet, or to check"),
    (":ai", "Let an AI write or suggest"),
    (":sprint", "Start or end a sprint"),
    (":sync", "Get the newest data now"),
    (":help", "All keys"),
    (":q, :quit", "Close, engine keeps running"),
    (":shutdown", "Stop the engine"),
];

/// What the key for sprints does on a board that has only a backlog.
pub const BOARD_OR_BACKLOG: &str = "Board or backlog";

/// The heading for keys that do nothing yet.
const LATER: &str = "Later";
const MOST_COLUMNS: usize = 3;
const GAP: usize = 3;

/// A heading with its keys or commands.
struct Group {
    name: &'static str,
    entries: Vec<Entry>,
}

struct Entry {
    /// Keys or commands.
    keys: String,
    what: String,
    target: Target,
}

impl Group {
    /// The heading and the entries.
    fn height(&self) -> usize {
        self.entries.len() + 1
    }
}

pub struct Help {
    groups: Vec<Group>,
    offset: usize,
    /// Rows that were visible in the last frame, and rows in total.
    size: Cell<(usize, usize)>,
}

impl Help {
    /// Leaves out what the board doesn't have.
    pub fn new(keymap: &KeyMap, board: BoardKind) -> Self {
        Self {
            groups: groups(keymap, board),
            offset: 0,
            size: Cell::default(),
        }
    }

    /// For the wheel: so many lines down, or up if negative.
    pub fn scroll(&mut self, lines: isize) {
        let (visible, total) = self.size.get();
        let last = total.saturating_sub(visible);
        let offset = self.offset.min(last);
        self.offset = offset.saturating_add_signed(lines).min(last);
    }

    pub fn on_cmd(&mut self, cmd: Cmd) {
        let (visible, total) = self.size.get();
        let last = total.saturating_sub(visible);
        let half = visible / 2;
        // The window may have grown since the last key.
        let offset = self.offset.min(last);
        self.offset = match cmd {
            Cmd::MoveDown => offset + 1,
            Cmd::MoveUp => offset.saturating_sub(1),
            Cmd::HalfDown => offset + half,
            Cmd::HalfUp => offset.saturating_sub(half),
            Cmd::Top => 0,
            Cmd::Bottom => last,
            _ => offset,
        }
        .min(last);
    }

    pub fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme, hits: &Hits) {
        hits.add(area, Target::Pane(Pane::Help));
        let columns = arrange(&self.groups, usize::from(area.width));
        let heights = columns.iter().map(|column| column.lines(theme).len());
        let total = heights.max().unwrap_or(0);
        let height = usize::from(area.height);
        // The last row says which part is visible, unless it is everything.
        let visible = if total > height {
            height.saturating_sub(1)
        } else {
            total
        };
        self.size.set((visible, total));
        let offset = self.offset.min(total.saturating_sub(visible));

        let mut x = area.x;
        for column in &columns {
            let lines = column.lines(theme).into_iter().skip(offset).take(visible);
            let columns_left = area.right().saturating_sub(x);
            for (y, (line, target)) in (area.y..).zip(lines) {
                let row = Rect::new(x, y, columns_left, 1);
                hits.add_row(row, [(line.width(), target)]);
                frame.render_widget(line, row);
            }
            let step = u16::try_from(column.width() + GAP).unwrap_or(area.width);
            x = x.saturating_add(step).min(area.right());
        }
        draw_position(frame, area, theme, (offset, visible, total));
    }
}

fn draw_position(
    frame: &mut Frame,
    area: Rect,
    theme: Theme,
    (offset, visible, total): (usize, usize, usize),
) {
    if total <= visible {
        return;
    }
    let text = format!("{}-{} of {total}", offset + 1, offset + visible);
    let line = Line::styled(text, theme.dim()).right_aligned();
    let last_row = Rect::new(area.x, area.bottom() - 1, area.width, 1);
    frame.render_widget(line, last_row);
}

/// The heading for a key, and what the key does. Those without a use so far
/// have a heading of their own.
fn place(action: &Action, board: BoardKind) -> (&'static str, &'static str) {
    match action.cmd {
        Cmd::ToggleSprint if !board.has_sprints() => (action.group, BOARD_OR_BACKLOG),
        Cmd::Rerun => (action.group, "Restart stopped engine"),
        cmd if cmd.is_later() => (LATER, action.description),
        _ => (action.group, action.description),
    }
}

/// The commands, because `:q` is what people look for first, and then the
/// groups in the order in which they are first used.
fn groups(keymap: &KeyMap, board: BoardKind) -> Vec<Group> {
    let has_sprints = board.has_sprints();
    let is_for_sprints = |names: &str| names == ":sprint";
    let commands = COMMANDS.iter();
    let commands = commands.filter(|(names, _)| has_sprints || !is_for_sprints(names));
    let commands = commands.map(|(names, what)| Entry {
        keys: names.to_string(),
        what: match *names {
            ":backlog" if board == BoardKind::Columns => "Open the list of stories".into(),
            _ => what.to_string(),
        },
        // Several names are the same command.
        target: Target::Typed(names.split(',').next().unwrap_or(names)),
    });
    let mut groups = vec![Group {
        name: "Commands",
        entries: commands.collect(),
    }];
    let bindings = keymap.bindings().iter();
    let is_known = |cmd| match cmd {
        Cmd::ToggleSprint => board.has_backlog(),
        Cmd::Sprints => has_sprints,
        _ => true,
    };
    for binding in bindings.filter(|x| is_known(x.action.cmd)) {
        let keys: Vec<_> = binding.keys.iter().map(|keys| display(keys)).collect();
        let keys = if keys.is_empty() {
            "no key".to_string()
        } else {
            keys.join(", ")
        };
        let (name, what) = place(binding.action, board);
        let entry = Entry {
            keys,
            what: what.to_string(),
            target: Target::Cmd(binding.action.cmd),
        };
        match groups.iter_mut().find(|group| group.name == name) {
            Some(group) => group.entries.push(entry),
            None => groups.push(Group {
                name,
                entries: vec![entry],
            }),
        }
    }
    // The least useful ones come last.
    groups.sort_by_key(|group| group.name == LATER);
    groups
}

/// Groups below each other.
struct Column<'a>(&'a [Group]);

impl Column<'_> {
    fn keys_width(&self) -> usize {
        let keys = self.entries().map(|entry| width(&entry.keys));
        keys.max().unwrap_or(0)
    }

    fn width(&self) -> usize {
        let texts = self.entries().map(|entry| width(&entry.what));
        self.keys_width() + 2 + texts.max().unwrap_or(0)
    }

    fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.0.iter().flat_map(|group| &group.entries)
    }

    /// Each with what a click on it does.
    fn lines(&self, theme: Theme) -> Vec<(Line<'static>, Option<Target>)> {
        let keys_width = self.keys_width();
        let mut lines = Vec::new();
        for group in self.0 {
            if !lines.is_empty() {
                lines.push((Line::default(), None));
            }
            lines.push((Line::styled(group.name, theme.title()), None));
            for entry in &group.entries {
                let keys = Span::styled(pad(&entry.keys, keys_width), theme.key());
                let line = Line::from(vec![keys, Span::raw(format!("  {}", entry.what))]);
                lines.push((line, Some(entry.target.clone())));
            }
        }
        lines
    }
}

/// The most columns that fit into the width, about equally high.
fn arrange(groups: &[Group], limit: usize) -> Vec<Column<'_>> {
    let fits = |columns: &Vec<Column>| {
        let widths: usize = columns.iter().map(|column| column.width() + GAP).sum();
        widths <= limit + GAP
    };
    (2..=MOST_COLUMNS)
        .rev()
        .map(|count| split(groups, count))
        .find(fits)
        .unwrap_or_else(|| vec![Column(groups)])
}

/// Splits the groups into at most `count` columns, as low as possible.
fn split(groups: &[Group], count: usize) -> Vec<Column<'_>> {
    let total: usize = groups.iter().map(|group| group.height() + 1).sum();
    (1..=total)
        .map(|height| fill(groups, height))
        .find(|columns| columns.len() <= count)
        .unwrap_or_else(|| vec![Column(groups)])
}

/// Starts a new column whenever a group would go beyond the height.
fn fill(groups: &[Group], height: usize) -> Vec<Column<'_>> {
    let mut columns = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (index, group) in groups.iter().enumerate() {
        if index > start && used + 1 + group.height() > height {
            columns.push(Column(&groups[start..index]));
            (start, used) = (index, 0);
        }
        used += group.height() + usize::from(index > start);
    }
    columns.push(Column(&groups[start..]));
    columns
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::command::complete;

    #[test]
    fn every_usable_command_is_explained() {
        let mut explained: Vec<_> = COMMANDS
            .iter()
            .flat_map(|(names, _)| names.split(", "))
            .map(|name| name.trim_start_matches(':'))
            .collect();
        explained.sort_unstable();

        assert_eq!(explained, complete(""));
    }

    #[test]
    fn keys_without_a_use_so_far_are_under_later() {
        let groups = groups(&KeyMap::default(), BoardKind::Sprints);

        let last = groups.last().expect("a group");
        assert_eq!(last.name, "Later");
        let mut keys: Vec<_> = last
            .entries
            .iter()
            .map(|entry| entry.keys.as_str())
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["a", "m", "p", "s", "t"]);
        // This is all that `r` does so far.
        let mut entries = groups.iter().flat_map(|group| &group.entries);
        let is_restart = |entry: &Entry| entry.what == "Restart stopped engine";
        assert!(entries.any(|entry| entry.keys == "r" && is_restart(entry)));
    }

    #[test]
    fn more_room_gives_more_columns() {
        let groups = groups(&KeyMap::default(), BoardKind::Sprints);

        for (width, columns) in [(40, 1), (78, 2), (118, 3)] {
            assert_eq!(arrange(&groups, width).len(), columns, "{width}");
        }
    }
}
