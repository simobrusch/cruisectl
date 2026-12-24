//! A number before a key, as in Neovim: `7j` moves down seven times.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Effect};
use crate::ui::command::Cmd;
use crate::ui::keymap::Press;

/// Longer lists than that are left with `G`.
const MOST: usize = 999;

impl App {
    /// Takes a digit as part of a number. Where a digit has a meaning of its own,
    /// it keeps that, unless a number has begun already.
    pub(super) fn takes_digit(&mut self, event: KeyEvent) -> bool {
        let KeyCode::Char(key) = event.code else {
            return false;
        };
        let digit = key.to_digit(10).and_then(|digit| digit.try_into().ok());
        let Some(digit): Option<usize> = digit else {
            return false;
        };
        // On some keyboards, digits need Shift.
        let others = event.modifiers.difference(KeyModifiers::SHIFT);
        let is_free = others.is_empty() && self.pending.is_empty();
        let begins = digit > 0 && self.is_number_free(event);
        if !is_free || (self.count.is_none() && !begins) {
            return false;
        }
        let count = self.count.unwrap_or_default();
        self.count = Some(count.saturating_mul(10).saturating_add(digit).min(MOST));
        true
    }

    /// In an open story, digits choose its tabs, so there are no numbers there.
    fn is_number_free(&self, event: KeyEvent) -> bool {
        let has_tabs = self.detail.is_some() && self.help.is_none();
        let press = self.press(&[], event);
        !has_tabs && matches!(press, Press::Nothing | Press::Run(Cmd::Tab(_)))
    }

    /// Runs a command as often as the number before it says. Only moving can be
    /// repeated: everything else happens once, so that a number typed by
    /// accident changes nothing more in Jira.
    pub(super) fn run_counted(&mut self, cmd: Cmd) -> Vec<Effect> {
        let Some(count) = self.count.take() else {
            return self.run(cmd);
        };
        match cmd {
            // Only the number is taken back.
            Cmd::Back => Vec::new(),
            // As in Neovim, the number is the line to go to.
            Cmd::Top | Cmd::Bottom => {
                let effects = self.run(Cmd::Top);
                let down = self.repeat(Cmd::MoveDown, count.saturating_sub(1));
                effects.into_iter().chain(down).collect()
            }
            // As in Neovim, this many cells.
            Cmd::Pane(cmd) if self.help.is_none() => self.run_on_panes(cmd, Some(count)),
            cmd if is_move(cmd) => self.repeat(cmd, count),
            cmd => self.run(cmd),
        }
    }

    fn repeat(&mut self, cmd: Cmd, count: usize) -> Vec<Effect> {
        (0..count).flat_map(|_| self.run(cmd)).collect()
    }

    /// Forgets the start of a sequence and the number before it.
    pub(super) fn forget_keys(&mut self) {
        self.pending.clear();
        self.count = None;
    }
}

fn is_move(cmd: Cmd) -> bool {
    matches!(
        cmd,
        Cmd::MoveLeft
            | Cmd::MoveDown
            | Cmd::MoveUp
            | Cmd::MoveRight
            | Cmd::HalfDown
            | Cmd::HalfUp
            | Cmd::NextMatch
            | Cmd::PreviousMatch
            | Cmd::NextChange
            | Cmd::PreviousChange
    )
}
