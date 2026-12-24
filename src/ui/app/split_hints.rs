//! The keys for panes that work now.

use super::App;
use super::hints::Hint;
use crate::ui::hits::Target;
use crate::ui::key::{Key, display};
use crate::ui::layout::{Arrangement, Direction, Flow};
use crate::ui::pane::Pane;
use crate::ui::{Cmd, PaneCmd};

const GO: [Cmd; 4] = [Cmd::PaneLeft, Cmd::PaneDown, Cmd::PaneUp, Cmd::PaneRight];
const MOVES: [PaneCmd; 4] = [
    PaneCmd::Move(Direction::Left),
    PaneCmd::Move(Direction::Down),
    PaneCmd::Move(Direction::Up),
    PaneCmd::Move(Direction::Right),
];
const SIZES: [PaneCmd; 4] = [
    PaneCmd::Shrink(Flow::Row),
    PaneCmd::Grow(Flow::Row),
    PaneCmd::Grow(Flow::Column),
    PaneCmd::Shrink(Flow::Column),
];
const READY_MADE: [PaneCmd; 4] = [
    PaneCmd::Arrange(Arrangement::Columns),
    PaneCmd::Arrange(Arrangement::Rows),
    PaneCmd::Arrange(Arrangement::Grid),
    PaneCmd::Arrange(Arrangement::Large),
];

fn one(cmd: PaneCmd) -> Vec<Cmd> {
    vec![Cmd::Pane(cmd)]
}

fn many(cmds: &[PaneCmd]) -> Vec<Cmd> {
    cmds.iter().copied().map(Cmd::Pane).collect()
}

impl App {
    /// Behind the other hints of the screen.
    pub(super) fn split_hints(&self) -> Vec<Hint> {
        if !self.panes.is_shown {
            return Vec::new();
        }
        let hints = self.pane_commands().into_iter();
        let hints = hints.filter(|(cmds, ..)| cmds.len() == 1);
        let hints = hints.filter_map(|(cmds, what)| {
            let cmd = cmds[0];
            Some(Hint::new(self.keys_for(cmd)?, what, Target::Cmd(cmd)))
        });
        hints.collect()
    }

    /// After the first key of a sequence for panes: what can follow it.
    pub(super) fn following_hints(&self) -> Option<Vec<Hint>> {
        if self.pending.is_empty() || !self.panes.is_shown {
            return None;
        }
        let hints = self.pane_commands().into_iter().filter_map(|(cmds, what)| {
            let keys: Vec<_> = cmds.iter().filter_map(|cmd| self.rest_of(*cmd)).collect();
            let target = match cmds[..] {
                [cmd] => Some(Target::Cmd(cmd)),
                _ => None,
            };
            let keys = keys.concat();
            (!keys.is_empty()).then_some(Hint { keys, what, target })
        });
        let hints: Vec<_> = hints.collect();
        (!hints.is_empty()).then_some(hints)
    }

    /// The keys that are left of a sequence that has begun.
    fn rest_of(&self, cmd: Cmd) -> Option<String> {
        let mut bindings = self.keymap.bindings().iter();
        let binding = bindings.find(|binding| binding.action.cmd == cmd)?;
        let mut rests = binding.keys.iter();
        let rest = rests.find_map(|keys: &Vec<Key>| keys.strip_prefix(&self.pending[..]))?;
        (!rest.is_empty()).then(|| display(rest))
    }

    /// Those that have an effect now, the most useful first. Those with several
    /// commands are for `following_hints` only.
    fn pane_commands(&self) -> Vec<(Vec<Cmd>, &'static str)> {
        let has_others = self.panes.count() > 1;
        let has_tabs = self.panes.tabs.list().len() > 1;
        let has_program = self.panes.open().is_some_and(|x| !x.has_ended());
        let is_chosen = self.panes.open().and_then(Pane::session);
        let is_chosen = is_chosen.is_some_and(|id| self.panes.together.has(id));
        let is_on = self.panes.together.is_on();
        let has_sizes = has_others && !self.is_one_at_a_time();
        let choose = if is_chosen { "Don't choose" } else { "Choose" };
        let together = if is_on {
            "Stop typing together"
        } else {
            "Type together"
        };
        let all = [
            (one(PaneCmd::Split(Flow::Row)), "Split", true),
            (one(PaneCmd::Split(Flow::Column)), "Split below", true),
            (one(PaneCmd::Close), "Close", !self.panes.is_alone()),
            (GO.to_vec(), "Go to", has_others),
            (many(&MOVES), "Move", has_others),
            (many(&SIZES), "Size", has_sizes),
            (one(PaneCmd::Equal), "Equal", has_sizes),
            (many(&READY_MADE), "Arrange", has_others),
            (one(PaneCmd::Zoom), "Full screen", has_sizes),
            (one(PaneCmd::NewTab), "New tab", true),
            (one(PaneCmd::NextTab), "Next tab", has_tabs),
            (one(PaneCmd::ToNewTab), "To a new tab", has_others),
            (one(PaneCmd::Choose), choose, has_program),
            (
                one(PaneCmd::TypeTogether),
                together,
                is_on || self.panes.together.is_ready(),
            ),
            (one(PaneCmd::Swap), "Swap", has_others),
        ];
        let works = all.into_iter().filter(|(.., works)| *works);
        works.map(|(cmds, what, _)| (cmds, what)).collect()
    }
}
